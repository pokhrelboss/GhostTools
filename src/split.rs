use crate::{
    engine::{Result, check, err, publish, run, tool},
    pictures::session,
};
use ort::{session::Session, value::Tensor};
use rustfft::{FftPlanner, num_complex::Complex32};
use sha2::{Digest, Sha256};
use std::{
    fs,
    io::{Read, Seek, SeekFrom, Write},
    path::{Path, PathBuf},
    process::Command,
    sync::atomic::AtomicBool,
};

const MODEL: &str = "sherpa-onnx-spleeter-2stems-int8";
const FILES: [(&str, &str); 2] = [
    (
        "vocals.int8.onnx",
        "6E9721864C0C1A6D86EAAE92DE71637B2DAEB3DF769C9C536053B46BE8DD10AA",
    ),
    (
        "accompaniment.int8.onnx",
        "53A96A0D1520B45B8F3CC53262E3725DEFB686FC3A17490932F050721F4583F1",
    ),
];
pub(crate) fn system_curl_tar() -> Result<(PathBuf, PathBuf)> {
    #[cfg(windows)]
    {
        let sys = PathBuf::from(std::env::var_os("SystemRoot").ok_or("Windows")?).join("System32");
        Ok((sys.join("curl.exe"), sys.join("tar.exe")))
    }
    #[cfg(not(windows))]
    {
        Ok((PathBuf::from("curl"), PathBuf::from("tar")))
    }
}
fn valid(dir: &Path) -> bool {
    FILES.iter().all(|(name, digest)| {
        fs::read(dir.join(name))
            .is_ok_and(|bytes| format!("{:X}", Sha256::digest(bytes)) == *digest)
    })
}
fn models(cache: &Path, cancel: &AtomicBool) -> Result<PathBuf> {
    let root = cache.join(MODEL);
    if valid(&root) {
        return Ok(root);
    }
    fs::create_dir_all(cache).map_err(err)?;
    let tmp = tempfile::tempdir_in(cache).map_err(err)?;
    let dir = tmp.path();
    let (curl, tar) = system_curl_tar()?;
    let mut get = Command::new(curl);
    get.current_dir(dir).args(["-q","--fail","--silent","--show-error","--location","--proto","=https","--max-time","300","--retry","2","-o","split.tar.bz2",&format!("https://github.com/k2-fsa/sherpa-onnx/releases/download/source-separation-models/{MODEL}.tar.bz2")]);
    run(get, dir, cancel)?;
    let hash = Sha256::digest(fs::read(dir.join("split.tar.bz2")).map_err(err)?);
    if format!("{hash:X}") != "C5DC8EDFA08CC9A6D82670FCCA15CFE671E446385E1A28C9DA8C1816D238EA17" {
        return Err("Spleeter SHA-256".into());
    }
    let mut extract = Command::new(tar);
    extract.current_dir(dir).args(["-xf", "split.tar.bz2"]);
    run(extract, dir, cancel)?;
    let tmp_model = dir.join(MODEL);
    if !valid(&tmp_model) {
        return Err("Spleeter SHA-256".into());
    }
    fs::create_dir_all(&root).map_err(err)?;
    for (name, _) in FILES {
        fs::rename(tmp_model.join(name), root.join(name)).map_err(err)?;
    }
    Ok(root)
}
const N: usize = 4096;
const H: usize = 1024;
const T: usize = 512;
const CONTEXT: usize = 16;
const BLOCK: usize = (T - 2 * CONTEXT) * H;
fn predict(net: &mut Session, input: &[f32]) -> Result<Vec<f32>> {
    let tensor = Tensor::from_array(([2usize, 1, T, H], input.to_vec())).map_err(err)?;
    let out = net.run(ort::inputs![tensor]).map_err(err)?;
    let (_, values) = out[0].try_extract_tensor::<f32>().map_err(err)?;
    if values.len() != input.len() {
        return Err("Spleeter shape".into());
    }
    Ok(values.to_vec())
}
// Stereo STFT, overlapping context at block edges. Soft ratios preserve phase.
// The residual is optionally split by time/frequency median filtering (HPSS).
fn render(dir: &Path, model: &Path, three: bool, cancel: &AtomicBool) -> Result<Vec<PathBuf>> {
    let mut voice = session(&model.join(FILES[0].0))?;
    let mut backing = session(&model.join(FILES[1].0))?;
    let mut input = fs::File::open(dir.join("input.f32")).map_err(err)?;
    let samples = input.metadata().map_err(err)?.len() as usize / 8;
    if samples == 0 {
        return Err("No audio".into());
    }
    let names = if three {
        vec!["Voice", "Music", "Effects"]
    } else {
        vec!["Voice", "Background"]
    };
    let paths: Vec<_> = names.iter().map(|s| dir.join(format!("{s}.f32"))).collect();
    let mut files = paths
        .iter()
        .map(fs::File::create)
        .collect::<std::io::Result<Vec<_>>>()
        .map_err(err)?;
    let mut planner = FftPlanner::new();
    let fft = planner.plan_fft_forward(N);
    let inverse = planner.plan_fft_inverse(N);
    let window: Vec<f32> = (0..N)
        .map(|i| 0.5 - 0.5 * (std::f32::consts::TAU * i as f32 / N as f32).cos())
        .collect();
    let mut bins = vec![Complex32::default(); N];
    for start in (0..samples).step_by(BLOCK) {
        check(cancel)?;
        let count = BLOCK.min(samples - start);
        let mut bytes = vec![0u8; (T * H + N) * 8];
        let offset = start.saturating_sub(CONTEXT * H);
        let pad = (CONTEXT * H).saturating_sub(start) * 8;
        input
            .seek(SeekFrom::Start(offset as u64 * 8))
            .map_err(err)?;
        let len = (bytes.len() - pad).min((samples - offset) * 8);
        input.read_exact(&mut bytes[pad..pad + len]).map_err(err)?;
        let pcm: Vec<_> = bytes
            .chunks_exact(4)
            .map(|b| f32::from_le_bytes(b.try_into().unwrap()))
            .collect();
        let mut mag = vec![0.; 2 * T * H];
        let transform = |ch: usize, t: usize, b: &mut [Complex32]| {
            for i in 0..N {
                b[i] = Complex32::new(pcm[2 * (t * H + i) + ch] * window[i], 0.);
            }
            fft.process(b);
        };
        for ch in 0..2 {
            for t in 0..T {
                transform(ch, t, &mut bins);
                for k in 0..H {
                    mag[(ch * T + t) * H + k] = bins[k].norm();
                }
            }
        }
        let a = predict(&mut voice, &mag)?;
        check(cancel)?;
        let b = predict(&mut backing, &mag)?;
        let mut tracks = vec![vec![0f32; 2 * count]; files.len()];
        for ch in 0..2 {
            for t in CONTEXT - 3..CONTEXT + count.div_ceil(H) {
                check(cancel)?;
                transform(ch, t, &mut bins);
                let mut music = vec![Complex32::default(); N];
                for k in 0..=N / 2 {
                    let j = (ch * T + t) * H + k.min(H - 1);
                    let mask = if k >= H {
                        0.
                    } else {
                        a[j].powi(2) / (a[j].powi(2) + b[j].powi(2) + 1e-10)
                    };
                    if three && k < H {
                        let mut temporal = [0f32; 13];
                        let mut spectral = temporal;
                        for u in 0..13 {
                            temporal[u] = mag[j + u * H - 6 * H];
                            spectral[u] =
                                mag[(ch * T + t) * H + (k + u).saturating_sub(6).min(H - 1)];
                        }
                        temporal.sort_unstable_by(f32::total_cmp);
                        spectral.sort_unstable_by(f32::total_cmp);
                        let tonal = temporal[6].powi(2);
                        music[k] =
                            bins[k] * ((1. - mask) * tonal / (tonal + spectral[6].powi(2) + 1e-10));
                    }
                    bins[k] *= mask;
                    if k > 0 && k < N / 2 {
                        bins[N - k] = bins[k].conj();
                        music[N - k] = music[k].conj();
                    }
                }
                inverse.process(&mut bins);
                if three {
                    inverse.process(&mut music);
                }
                for i in 0..N {
                    let p = t * H + i;
                    if p < CONTEXT * H || p >= CONTEXT * H + count {
                        continue;
                    }
                    let j = (p - CONTEXT * H) * 2 + ch;
                    let w = window[i] / (1.5 * N as f32);
                    tracks[0][j] += bins[i].re * w;
                    if three {
                        tracks[1][j] += music[i].re * w;
                    }
                }
            }
        }
        for i in 0..count * 2 {
            let rest = pcm[2 * CONTEXT * H + i] - tracks[0][i];
            if three {
                tracks[2][i] = rest - tracks[1][i];
            } else {
                tracks[1][i] = rest
            }
        }
        for (file, track) in files.iter_mut().zip(tracks) {
            let data: Vec<u8> = track.into_iter().flat_map(f32::to_le_bytes).collect();
            file.write_all(&data).map_err(err)?;
        }
    }
    Ok(paths)
}
pub fn separate(
    src: &Path,
    output: &Path,
    cache: &Path,
    three: bool,
    cancel: &AtomicBool,
) -> Result<Vec<PathBuf>> {
    let dest = output.join("Audio");
    fs::create_dir_all(&dest).map_err(err)?;
    let tmp = tempfile::tempdir_in(&dest).map_err(err)?;
    let dir = tmp.path();
    let model = models(cache, cancel)?;
    let mut decode = Command::new(tool("ffmpeg.exe"));
    decode
        .args(["-v", "error", "-i"])
        .arg(src)
        .args(["-map", "0:a:0", "-ar", "44100", "-ac", "2", "-f", "f32le"])
        .arg(dir.join("input.f32"));
    run(decode, dir, cancel)?;
    let mut files = vec![];
    for raw in render(dir, &model, three, cancel)? {
        let out = dir.join(format!(
            "{} - {}.flac",
            src.file_stem()
                .unwrap_or_default()
                .to_string_lossy()
                .chars()
                .take(80)
                .collect::<String>(),
            raw.file_stem().unwrap().to_string_lossy()
        ));
        let mut convert = Command::new(tool("ffmpeg.exe"));
        convert
            .args([
                "-v", "error", "-f", "f32le", "-ar", "44100", "-ac", "2", "-i",
            ])
            .arg(raw)
            .arg(&out);
        run(convert, dir, cancel)?;
        files.push(out);
    }
    check(cancel)?;
    files.iter().map(|f| publish(f, &dest)).collect()
}

#[test]
#[ignore = "Downloads verified Spleeter models"]
fn stems() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    let cache = std::env::var_os("GHOSTTOOLS_TEST_MODELS")
        .map(PathBuf::from)
        .unwrap_or_else(|| dir.into());
    let src = dir.join("sample.wav");
    assert!(
        Command::new(tool("ffmpeg.exe"))
            .args([
                "-v",
                "error",
                "-f",
                "lavfi",
                "-i",
                "sine=frequency=440:duration=1"
            ])
            .arg(&src)
            .status()
            .unwrap()
            .success()
    );
    let result = separate(&src, dir, &cache, true, &AtomicBool::new(false)).unwrap();
    assert_eq!(result.len(), 3);
    for f in result {
        assert!(fs::metadata(f).unwrap().len() > 8290);
    }
}
