//! File link: upload one file to the public ppng.io relay through Node.
use super::{ACCENT, FIELD, LINE, MUTED, RED, TEXT, tr};
use eframe::egui::{
    self, Align2, Button, Context, CursorIcon, FontId, Margin, ProgressBar, RichText, Sense,
    Stroke, StrokeKind, TextEdit, Ui, vec2,
};
use ghosttools::engine;
use std::{
    io::{BufRead, BufReader},
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::mpsc,
    time::Duration,
};

const PROGRAM: &str = concat!(
    include_str!("../../ui/send.cjs"),
    r#"
process.stdin.on('end',()=>process.exit(2)).resume();
transfer(process.argv[1],process.argv[2],Number(process.argv[3]),msg=>console.log(msg))
.then(()=>{console.log('done');process.exit(0)},e=>{console.log('error '+e.message);process.exit(1)});
"#
);

struct Upload {
    child: Child,
    rx: mpsc::Receiver<String>,
    url: String,
    bytes: u64,
    ready: bool,
    sending: bool,
    copied: bool,
}
impl Drop for Upload {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}
impl Upload {
    fn start(file: &Path, len: u64) -> std::io::Result<Self> {
        let url = format!("https://ppng.io/{}", uuid::Uuid::new_v4().simple());
        Self::connect(file, len, url)
    }
    fn connect(file: &Path, len: u64, url: String) -> std::io::Result<Self> {
        let mut cmd = engine::hidden(Command::new(engine::tool("node.exe")));
        let mut child = cmd
            .env_remove("NODE_OPTIONS")
            .env_remove("NODE_TLS_REJECT_UNAUTHORIZED")
            .args(["-e", PROGRAM, "--", &url])
            .arg(file)
            .arg(len.to_string())
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()?;
        let reader = BufReader::new(child.stdout.take().unwrap());
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            for line in reader.lines().map_while(|line| line.ok()) {
                if tx.send(line).is_err() {
                    break;
                }
            }
        });
        Ok(Self {
            child,
            rx,
            url,
            bytes: 0,
            ready: false,
            sending: false,
            copied: false,
        })
    }
    fn poll(&mut self) -> Option<String> {
        loop {
            match self.rx.try_recv() {
                Ok(line) => match line.as_str() {
                    "waiting" => self.ready = true,
                    "sending" => self.sending = true,
                    "done" => return Some(line),
                    _ if line.starts_with("error ") => return Some(line),
                    _ => {
                        if let Ok(bytes) = line.parse() {
                            self.bytes = bytes;
                        }
                    }
                },
                Err(mpsc::TryRecvError::Disconnected) => return Some("error network".into()),
                Err(mpsc::TryRecvError::Empty) => return None,
            }
        }
    }
}

pub fn bytes(n: u64) -> String {
    let mut value = n as f64;
    for unit in ["B", "KB", "MB", "GB", "TB", "PB"] {
        if value < 1024. {
            return format!("{value:.1} {unit}");
        }
        value /= 1024.;
    }
    format!("{n} B")
}

#[derive(Default)]
pub struct Panel {
    file: Option<(PathBuf, u64)>,
    upload: Option<Upload>,
    status: String,
}

impl Panel {
    pub fn active(&self) -> bool {
        self.upload.is_some()
    }

    pub fn poll(&mut self, ctx: &Context) {
        if let Some(upload) = &mut self.upload {
            if let Some(msg) = upload.poll() {
                self.status = msg;
                self.upload = None;
            }
            ctx.request_repaint_after(Duration::from_millis(250));
        }
    }

    fn select(&mut self, path: PathBuf) {
        self.file = None;
        if let Ok(meta) = path.metadata()
            && meta.is_file()
            && meta.len() > 0
        {
            self.file = Some((path, meta.len()));
            self.status.clear();
        } else {
            self.status = "empty".into();
        }
    }

    pub fn ui(&mut self, ui: &mut Ui, en: bool, notice: &mut String) {
        let t = |cs: &'static str, eng: &'static str| tr(en, cs, eng);
        if self.upload.is_some() {
            self.uploading_ui(ui, en, t);
        } else {
            self.pick_ui(ui, en, t, notice);
        }
    }

    fn pick_ui(
        &mut self,
        ui: &mut Ui,
        en: bool,
        t: impl Fn(&'static str, &'static str) -> &'static str,
        notice: &mut String,
    ) {
        let width = ui.available_width();
        let (zone, hover) = ui.allocate_exact_size(vec2(width, 112.), Sense::click());
        let drag = ui.input(|i| !i.raw.hovered_files.is_empty());
        let hot = hover.hovered() || drag;
        ui.painter().rect(
            zone,
            10,
            FIELD,
            Stroke::new(1_f32, if hot { ACCENT } else { LINE }),
            StrokeKind::Inside,
        );
        let (title, detail) = match &self.file {
            Some((path, size)) => (
                path.file_name()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .into_owned(),
                format!("{}  ·  {}", bytes(*size), t("Změnit soubor", "Change file")),
            ),
            None => (
                t("Přetáhni sem soubor", "Drop a file here").to_owned(),
                t("nebo ho vyber kliknutím", "or click to browse").to_owned(),
            ),
        };
        ui.painter().text(
            zone.center() - vec2(0., 15.),
            Align2::CENTER_CENTER,
            &title,
            FontId::proportional(17.),
            TEXT,
        );
        ui.painter().text(
            zone.center() + vec2(0., 13.),
            Align2::CENTER_CENTER,
            &detail,
            FontId::proportional(13.),
            ACCENT,
        );
        if let Some((file, _)) = &self.file {
            hover.clone().on_hover_text(file.display().to_string());
        }
        let dropped: Vec<PathBuf> = ui.ctx().input(|i| {
            i.raw
                .dropped_files
                .iter()
                .filter_map(|f| f.path.clone())
                .collect()
        });
        if dropped.len() > 1 {
            self.file = None;
            self.status = "multiple".into();
        } else if let Some(path) = dropped.into_iter().next() {
            self.select(path);
        } else if hover.on_hover_cursor(CursorIcon::PointingHand).clicked()
            && let Some(file) = rfd::FileDialog::new().pick_file()
        {
            self.select(file);
        }
        ui.label(t(
            "Jednorázový odkaz · bez účtu",
            "One-time link · no account",
        ));
        ui.colored_label(
            MUTED,
            t(
                "Přes ppng.io může soubor stáhnout první, kdo odkaz otevře. Služba vidí obsah. Nesdílej citlivá data.",
                "The first to open the link downloads via ppng.io. The relay can read the file. Avoid sensitive data.",
            ),
        );
        ui.add_space(8.);
        if ui.horizontal(|ui| ui
            .add_enabled(
                self.file.is_some(),
                Button::new(RichText::new(t("Vytvořit odkaz", "Create link")).color(super::BG).family(super::bold_family())).fill(super::ACCENT)
                    .min_size(vec2(width, 38.)),
            )).inner
            .clicked()
            && let Some((path, size)) = &self.file
        {
            match Upload::start(path, *size) {
                Ok(upload) => {
                    self.upload = Some(upload);
                    self.status.clear();
                    ui.ctx().request_repaint();
                }
                Err(e) => *notice = e.to_string(),
            }
        }
        if !self.status.is_empty() {
            let (status, color) = match self.status.as_str() {
                "done" => (
                    t(
                        "Přenos dokončen. Odkaz už neplatí.",
                        "Transfer complete. Link expired.",
                    )
                    .to_owned(),
                    ACCENT,
                ),
                "stopped" => (
                    t("Sdílení ukončeno.", "Sharing stopped.").to_owned(),
                    ACCENT,
                ),
                "multiple" => (
                    t("Vyber jen jeden soubor.", "Choose just one file.").to_owned(),
                    RED,
                ),
                "empty" => (
                    t("Vyber neprázdný soubor.", "Choose a non-empty file.").to_owned(),
                    RED,
                ),
                "error expired" => (
                    t(
                        "Odkaz po 30 minutách vypršel.",
                        "Link expired after 30 minutes.",
                    )
                    .to_owned(),
                    RED,
                ),
                "error changed" => (
                    t(
                        "Soubor se změnil. Vyber ho znovu.",
                        "File changed. Choose it again.",
                    )
                    .to_owned(),
                    RED,
                ),
                _ => (
                    t(
                        "Přenos se nezdařil. Zkontroluj připojení a vytvoř nový odkaz.",
                        "Transfer failed. Check your connection and create a new link.",
                    )
                    .to_owned(),
                    RED,
                ),
            };
            ui.colored_label(color, status);
        }
        let _ = en;
        ui.add_space(4.);
        ui.label(
            RichText::new(t(
                "Nech GhostTools spuštěný. Příjemce má 30 minut na zahájení stahování.",
                "Keep GhostTools running. The recipient has 30 minutes to start downloading.",
            ))
            .size(12.)
            .color(MUTED),
        );
    }

    fn uploading_ui(
        &mut self,
        ui: &mut Ui,
        en: bool,
        t: impl Fn(&'static str, &'static str) -> &'static str,
    ) {
        let width = ui.available_width();
        let Some(u) = &mut self.upload else { return };
        let (file, len) = self.file.as_ref().unwrap();
        ui.add(
            egui::Label::new(
                RichText::new(file.file_name().unwrap_or_default().to_string_lossy()).strong(),
            )
            .truncate(),
        );
        ui.colored_label(
            ACCENT,
            if u.sending {
                t("Odesílám", "Sending")
            } else if u.ready {
                t("Čekám na stažení", "Waiting for download")
            } else {
                t("Připojuji se k ppng.io…", "Connecting to ppng.io…")
            },
        );
        if u.ready && !u.sending {
            let mut url = u.url.clone();
            ui.add(
                TextEdit::singleline(&mut url)
                    .margin(Margin::symmetric(8, 6))
                    .desired_width(f32::INFINITY),
            );
            if ui.horizontal(|ui| ui
                .add(
                    Button::new(
                        RichText::new(if u.copied {
                            t("Zkopírováno", "Copied")
                        } else {
                            t("Kopírovat odkaz", "Copy link")
                        })
                        .color(super::BG).family(super::bold_family()),
                    ).fill(super::ACCENT)
                    .min_size(vec2(width, 38.)),
                )).inner
                .clicked()
            {
                ui.ctx().copy_text(u.url.clone());
                u.copied = true;
            }
        } else if u.sending {
            ui.add(
                ProgressBar::new((u.bytes as f64 / *len as f64) as f32)
                    .fill(ACCENT)
                    .text(format!("{} / {}", bytes(u.bytes), bytes(*len))),
            );
        }
        ui.add_space(6.);
        if ui.horizontal(|ui| ui
            .add(Button::new(t("Ukončit sdílení", "Stop sharing")).min_size(vec2(width, 36.)))).inner
            .clicked()
        {
            self.upload = None;
            self.status = "stopped".into();
            return;
        }
        let _ = en;
        ui.label(
            RichText::new(t(
                "Nech GhostTools spuštěný. Automatický náhled v chatu může odkaz spotřebovat. Pošli ho bez náhledu.",
                "Keep GhostTools running. Disable chat link previews so they don't use up the link.",
            ))
            .size(12.)
            .color(MUTED),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::time::Instant;

    fn node_available() -> bool {
        Command::new("node")
            .arg("--version")
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .is_ok_and(|s| s.success())
    }

    #[test]
    fn link_streams_from_node_to_test_relay() {
        if !node_available() {
            return;
        }
        let folder = tempfile::tempdir().unwrap();
        let file = folder.path().join("Příběh #1.dat");
        let sample = (0..1_200_781).map(|i| (i % 251) as u8).collect::<Vec<_>>();
        std::fs::write(&file, &sample).unwrap();
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/random", listener.local_addr().unwrap());
        let mut upload = Upload::connect(&file, sample.len() as u64, url).unwrap();
        listener.set_nonblocking(true).unwrap();
        let start = Instant::now();
        let wait = || {
            assert!(start.elapsed() < Duration::from_secs(10));
            std::thread::sleep(Duration::from_millis(10));
        };
        let stream = loop {
            if let Ok((s, _)) = listener.accept() {
                break s;
            }
            wait();
        };
        stream.set_nonblocking(false).unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(5)))
            .unwrap();
        let mut stream = BufReader::new(stream);
        let mut header = String::new();
        while !header.ends_with("\r\n\r\n") {
            assert_ne!(stream.read_line(&mut header).unwrap(), 0);
        }
        assert!(
            header.starts_with("PUT /random HTTP/1.1")
                && header.contains("filename*=UTF-8''P%C5%99")
        );
        assert!(header.contains(&format!("Content-Length: {}", sample.len())));
        let greeting = "[INFO] Waiting for 1 receiver(s)...\n";
        let begin = "[INFO] Start sending to 1 receiver(s)!\n";
        let end = "[INFO] All receiver(s) was/were received successfully.\n";
        write!(
            stream.get_mut(),
            "HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n{greeting}",
            greeting.len() + begin.len() + end.len()
        )
        .unwrap();
        while !upload.ready {
            assert!(upload.poll().is_none());
            wait();
        }
        assert!(!upload.sending && stream.buffer().is_empty());
        stream.get_mut().write_all(begin.as_bytes()).unwrap();
        let mut bytes = vec![0; sample.len()];
        stream.read_exact(&mut bytes).unwrap();
        assert_eq!(bytes, sample);
        stream.get_mut().write_all(end.as_bytes()).unwrap();
        loop {
            if let Some(msg) = upload.poll() {
                assert_eq!(msg, "done");
                break;
            }
            wait();
        }
    }
}
