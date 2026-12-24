//! Restore: recover deleted files from a block device using PhotoRec.
//!
//! The device is scanned read-only by PhotoRec; recovered files go into the
//! chosen destination folder. Writing recovered data back to the source
//! filesystem can overwrite the files we are trying to recover, so it is
//! rejected when both paths resolve to the same mounted filesystem.
use super::{ACCENT, MUTED, RED, tr};
use eframe::egui::{self, Button, ComboBox, Context, RichText, TextEdit, Ui, vec2};
use ghosttools::engine;
use ghosttools::system;
use std::{
    fs, io,
    os::unix::fs::MetadataExt,
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::mpsc,
    thread,
    time::Duration,
};

#[derive(Clone, Default)]
struct Device {
    name: String,
    size: u64,
    mounts: Vec<(String, String)>,
    whole_disk: bool,
    removable: bool,
}

impl Device {
    fn path(&self) -> String {
        format!("/dev/{}", self.name)
    }
    fn label(&self, en: bool) -> String {
        let mut label = format!("{} · {}", self.path(), human(self.size));
        if let Some((mount, fstype)) = self.mounts.first() {
            label.push_str(&format!(" · {fstype} · {mount}"));
            if self.mounts.len() > 1 {
                label.push_str(&format!(" +{}", self.mounts.len() - 1));
            }
        } else if self.whole_disk {
            label.push_str(tr(en, " · disk", " · disk"));
        } else {
            label.push_str(tr(en, " · nepřipojeno", " · unmounted"));
        }
        if self.removable {
            label.push_str(tr(en, " · odnímatelné", " · removable"));
        }
        label
    }
}

#[derive(Clone, Debug, PartialEq)]
struct Mount {
    source: String,
    target: String,
    fstype: String,
}

fn unescape_mount(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'\\'
            && i + 3 < bytes.len()
            && bytes[i + 1..=i + 3]
                .iter()
                .all(|b| (b'0'..=b'7').contains(b))
        {
            let value = ((bytes[i + 1] - b'0') as u16) * 64
                + ((bytes[i + 2] - b'0') as u16) * 8
                + (bytes[i + 3] - b'0') as u16;
            out.push(value as u8);
            i += 4;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn parse_mounts(text: &str) -> Vec<Mount> {
    text.lines()
        .filter_map(|line| {
            let mut parts = line.split_whitespace();
            let source = unescape_mount(parts.next()?);
            let target = unescape_mount(parts.next()?);
            let fstype = parts.next()?.to_owned();
            Some(Mount {
                source,
                target,
                fstype,
            })
        })
        .collect()
}

fn plausible_device(name: &str) -> bool {
    !["loop", "ram", "zram", "sr", "fd", "pt", "nbd", "mtdblock"]
        .iter()
        .any(|prefix| name.starts_with(prefix))
}

fn list_devices() -> Vec<Device> {
    let mounts = fs::read_to_string("/proc/mounts")
        .map(|text| parse_mounts(&text))
        .unwrap_or_default();
    let mut devices = Vec::new();
    let Ok(entries) = fs::read_dir("/sys/class/block") else {
        return devices;
    };
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if !plausible_device(&name) {
            continue;
        }
        let dir = entry.path();
        let sectors: u64 = fs::read_to_string(dir.join("size"))
            .ok()
            .and_then(|s| s.trim().parse().ok())
            .unwrap_or(0);
        if sectors == 0 {
            continue;
        }
        let path = format!("/dev/{name}");
        if !Path::new(&path).exists() {
            continue;
        }
        let whole_disk = !dir.join("partition").exists();
        let removable = fs::read_to_string(dir.join("removable"))
            .map(|s| s.trim() == "1")
            .unwrap_or(false);
        let attached: Vec<(String, String)> = mounts
            .iter()
            .filter(|m| m.source == path || Path::new(&m.source).file_name() == Some(name.as_ref()))
            .map(|m| (m.target.clone(), m.fstype.clone()))
            .collect();
        devices.push(Device {
            name,
            size: sectors * 512,
            mounts: attached,
            whole_disk,
            removable,
        });
    }
    devices.sort_by(|a, b| a.name.cmp(&b.name));
    devices
}

fn pick_default(devices: &[Device]) -> String {
    devices
        .iter()
        .find(|d| d.removable && !d.whole_disk && d.mounts.is_empty())
        .or_else(|| {
            devices
                .iter()
                .find(|d| !d.whole_disk && d.mounts.is_empty())
        })
        .or_else(|| {
            devices
                .iter()
                .find(|d| !d.mounts.iter().any(|(m, _)| m == "/"))
        })
        .or_else(|| devices.first())
        .map(Device::path)
        .unwrap_or_default()
}

fn human(n: u64) -> String {
    let mut value = n as f64;
    for unit in ["B", "KB", "MB", "GB", "TB", "PB"] {
        if value < 1024. {
            return format!("{value:.1} {unit}");
        }
        value /= 1024.;
    }
    format!("{n} B")
}

fn existing_ancestor(path: &Path) -> Option<&Path> {
    let mut current = Some(path);
    while let Some(p) = current {
        if p.exists() {
            return Some(p);
        }
        current = p.parent();
    }
    None
}

fn same_filesystem(device: &Device, destination: &Path) -> bool {
    let Some(ancestor) = existing_ancestor(destination) else {
        return false;
    };
    let Ok(meta) = fs::metadata(ancestor) else {
        return false;
    };
    let dev = meta.dev();
    device
        .mounts
        .iter()
        .any(|(mount, _)| fs::metadata(mount).map(|m| m.dev() == dev).unwrap_or(false))
}

fn filter_formats(filter: &str) -> Option<&'static [&'static str]> {
    match filter {
        "images" => Some(&["jpg", "png", "gif", "bmp", "tif", "cr2", "nef", "raw"]),
        "video" => Some(&["mov", "mp4", "m4v", "mkv", "avi", "flv", "wmv", "mpg"]),
        "documents" => Some(&[
            "pdf", "doc", "xls", "ppt", "odt", "ods", "odp", "rtf", "txt", "zip", "rar", "7z",
        ]),
        "audio" => Some(&["mp3", "wav", "ogg", "flac", "m4a", "wma"]),
        _ => None,
    }
}

fn photorec_options(filter: &str) -> String {
    match filter_formats(filter) {
        Some(formats) => {
            let mut options = String::from("fileopt,everything,disable");
            for format in formats {
                options.push(',');
                options.push_str(format);
                options.push_str(",enable");
            }
            options.push_str(",search");
            options
        }
        None => "fileopt,everything,enable,search".into(),
    }
}

fn recovery_args(source: &str, destination: &Path, filter: &str) -> Vec<String> {
    vec![
        "/log".into(),
        "/d".into(),
        destination.to_string_lossy().into_owned(),
        "/cmd".into(),
        source.into(),
        photorec_options(filter),
    ]
}

fn shell_quote(s: &str) -> String {
    if !s.is_empty()
        && s.chars()
            .all(|c| c.is_ascii_alphanumeric() || "_./:=+,-@%".contains(c))
    {
        return s.to_owned();
    }
    format!("'{}'", s.replace('\'', "'\\''"))
}

fn command_text(prefix: &str, exe: &Path, args: &[String]) -> String {
    let mut parts = Vec::new();
    if !prefix.is_empty() {
        parts.push(prefix.to_owned());
    }
    parts.push(shell_quote(&exe.to_string_lossy()));
    parts.extend(args.iter().map(|arg| shell_quote(arg)));
    parts.join(" ")
}

fn find_on_path(name: &str) -> Option<PathBuf> {
    std::env::split_paths(&std::env::var_os("PATH")?)
        .map(|dir| dir.join(name))
        .find(|path| path.is_file())
}

fn photorec_binary() -> Option<PathBuf> {
    let bundled = engine::tools().join("photorec");
    if bundled.is_file() {
        Some(bundled)
    } else {
        find_on_path("photorec")
    }
}

enum Elevation {
    Root,
    Pkexec(PathBuf),
    Missing,
}

fn elevation() -> Elevation {
    if unsafe { libc::geteuid() } == 0 {
        return Elevation::Root;
    }
    match find_on_path("pkexec") {
        Some(path) => Elevation::Pkexec(path),
        None => Elevation::Missing,
    }
}

fn spawn_recovery(
    photorec: &Path,
    elevation: &Elevation,
    args: &[String],
    directory: &Path,
) -> io::Result<Child> {
    let mut command = match elevation {
        Elevation::Root => Command::new(photorec),
        Elevation::Pkexec(pkexec) => {
            let mut command = Command::new(pkexec);
            command.arg(photorec);
            command
        }
        Elevation::Missing => {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "pkexec is not installed",
            ));
        }
    };
    command
        .args(args)
        .current_dir(directory)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
}

#[derive(Default)]
pub struct Panel {
    devices: Vec<Device>,
    loaded: bool,
    source: String,
    destination: String,
    filter: String,
    running: Option<mpsc::Receiver<io::Result<std::process::ExitStatus>>>,
    message: String,
    error: bool,
}

impl Panel {
    pub fn active(&self) -> bool {
        self.running.is_some()
    }

    pub fn poll(&mut self, ctx: &Context, en: bool) {
        let Some(rx) = &self.running else { return };
        match rx.try_recv() {
            Ok(Ok(status)) => {
                self.running = None;
                self.error = !status.success();
                self.message = if status.success() {
                    tr(
                        en,
                        "Obnova skončila. Výsledky jsou ve složce recup_dir.* v cíli.",
                        "Recovery finished. Results are in recup_dir.* inside the destination.",
                    )
                    .into()
                } else {
                    tr(
                        en,
                        "PhotoRec skončil s chybou. Zkontroluj oprávnění a cílovou složku.",
                        "PhotoRec exited with an error. Check permissions and the destination.",
                    )
                    .into()
                };
            }
            Ok(Err(e)) => {
                self.running = None;
                self.error = true;
                self.message = e.to_string();
            }
            Err(mpsc::TryRecvError::Empty) => {
                ctx.request_repaint_after(Duration::from_millis(250));
            }
            Err(mpsc::TryRecvError::Disconnected) => {
                self.running = None;
                self.error = true;
                self.message = tr(
                    en,
                    "Obnovu se nepodařilo dokončit.",
                    "Recovery could not be completed.",
                )
                .into();
            }
        }
    }

    pub fn ui(&mut self, ui: &mut Ui, en: bool, folder: &Path) {
        let t = |cs: &'static str, eng: &'static str| tr(en, cs, eng);
        let width = ui.available_width();
        if !self.loaded {
            self.devices = list_devices();
            self.source = pick_default(&self.devices);
            self.loaded = true;
        }
        if self.destination.is_empty() {
            self.destination = folder.join("Recovered").to_string_lossy().into_owned();
        }
        if self.filter.is_empty() {
            self.filter = "images".into();
        }
        ui.colored_label(
            if self.devices.is_empty() { RED } else { MUTED },
            t(
                "Na zdrojový disk nic neukládej. Přepsaná data už nelze obnovit.",
                "Stop writing to the source drive. Overwritten data cannot be recovered.",
            ),
        );
        ui.add_space(4.);
        if !self.devices.iter().any(|d| d.path() == self.source) {
            self.source = pick_default(&self.devices);
        }
        let mut refresh = false;
        ui.horizontal(|ui| {
            ui.label(t("Hledat na", "Search on"));
            let selected = self
                .devices
                .iter()
                .find(|d| d.path() == self.source)
                .map(|d| d.label(en))
                .unwrap_or_else(|| self.source.clone());
            ComboBox::from_id_salt("restore-source")
                .width((ui.available_width() - 96.).max(120.))
                .selected_text(selected)
                .show_ui(ui, |ui| {
                    for device in &self.devices {
                        ui.selectable_value(&mut self.source, device.path(), device.label(en));
                    }
                });
            if ui.button(t("Obnovit", "Refresh")).clicked() {
                refresh = true;
            }
        });
        if refresh {
            self.devices = list_devices();
            if !self.devices.iter().any(|d| d.path() == self.source) {
                self.source = pick_default(&self.devices);
            }
        }
        if self.devices.is_empty() {
            ui.colored_label(
                RED,
                t(
                    "Nenalezeno žádné blokové zařízení.",
                    "No block devices were found.",
                ),
            );
        }
        ui.add_space(4.);
        ui.label(t("Obnovit na", "Recover to"));
        ui.horizontal(|ui| {
            ui.add(
                TextEdit::singleline(&mut self.destination)
                    .margin(egui::Margin::symmetric(8, 6))
                    .desired_width((ui.available_width() - 132.).max(120.)),
            );
            if ui.button(t("Vybrat složku…", "Choose folder…")).clicked()
                && let Some(dir) = rfd::FileDialog::new().pick_folder()
            {
                self.destination = dir.to_string_lossy().into_owned();
            }
        });
        let destination = PathBuf::from(self.destination.trim());
        let device = self.devices.iter().find(|d| d.path() == self.source);
        let same_disk = device.is_some_and(|d| same_filesystem(d, &destination));
        if !self.destination.trim().is_empty() && !destination.is_absolute() {
            ui.colored_label(
                RED,
                t(
                    "Zadej absolutní cestu k cílové složce.",
                    "Enter an absolute path for the destination folder.",
                ),
            );
        }
        if same_disk {
            ui.colored_label(
                RED,
                t(
                    "Cíl je na stejném souborovém systému jako zdroj. Vyber jiný disk nebo složku.",
                    "The destination is on the same filesystem as the source. Choose another disk or folder.",
                ),
            );
        }
        let filters = [
            ("images", t("Fotky", "Photos")),
            ("video", "Video"),
            ("documents", t("Dokumenty", "Documents")),
            ("audio", "Audio"),
            ("all", t("Vše", "All")),
        ];
        ui.horizontal(|ui| {
            ui.label(t("Typ souborů", "File types"));
            let selected = filters
                .iter()
                .find(|(id, _)| *id == self.filter)
                .map(|(_, name)| *name)
                .unwrap_or(self.filter.as_str());
            ComboBox::from_id_salt("restore-filter")
                .width((ui.available_width() - 110.).max(120.))
                .selected_text(selected)
                .show_ui(ui, |ui| {
                    for (id, name) in filters {
                        ui.selectable_value(&mut self.filter, id.to_owned(), name);
                    }
                });
        });
        let photorec = photorec_binary();
        if photorec.is_none() {
            ui.colored_label(
                RED,
                t(
                    "Je potřeba PhotoRec (balíček testdisk).",
                    "PhotoRec is required (testdisk package).",
                ),
            );
        }
        let elevator = elevation();
        let (prefix, missing_elevation) = match &elevator {
            Elevation::Root => ("", false),
            Elevation::Pkexec(_) => ("pkexec", false),
            Elevation::Missing => ("sudo", true),
        };
        if missing_elevation {
            ui.colored_label(
                RED,
                t(
                    "Chybí pkexec. Příkaz můžeš spustit ručně v terminálu.",
                    "pkexec is missing. You can run the command manually in a terminal.",
                ),
            );
        }
        let source_ok = !self.source.is_empty();
        let destination_ok = !self.destination.trim().is_empty() && destination.is_absolute();
        let args = recovery_args(&self.source, &destination, &self.filter);
        let exe = photorec
            .clone()
            .unwrap_or_else(|| PathBuf::from("photorec"));
        let command = command_text(prefix, &exe, &args);
        ui.add_space(6.);
        ui.add(egui::Label::new(RichText::new(command.clone()).monospace().color(MUTED)).wrap());
        ui.horizontal(|ui| {
            if ui.button(t("Kopírovat příkaz", "Copy command")).clicked() {
                ui.ctx().copy_text(command.clone());
            }
            if destination.is_dir() && ui.button(t("Otevřít složku", "Open folder")).clicked() {
                let _ = system::explore(&destination, false);
            }
        });
        ui.add_space(6.);
        if self.running.is_some() {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label(t("Obnova běží…", "Recovery is running…"));
            });
        }
        let can_launch = photorec.is_some()
            && source_ok
            && destination_ok
            && !same_disk
            && !missing_elevation
            && self.running.is_none();
        if ui.horizontal(|ui| ui
            .add_enabled(
                can_launch,
                Button::new(RichText::new(t("Spustit obnovu", "Start recovery")).color(super::BG).family(super::bold_family())).fill(super::ACCENT)
                    .min_size(vec2(width, 38.)),
            )).inner
            .clicked()
        {
            self.error = false;
            self.message.clear();
            if let Err(e) = fs::create_dir_all(&destination) {
                self.error = true;
                self.message = e.to_string();
            } else {
                match spawn_recovery(&exe, &elevator, &args, &destination) {
                    Ok(mut child) => {
                        let (tx, rx) = mpsc::channel();
                        thread::spawn(move || {
                            let status = child.wait();
                            let _ = tx.send(status);
                        });
                        self.running = Some(rx);
                        ui.ctx().request_repaint();
                    }
                    Err(e) => {
                        self.error = true;
                        self.message = e.to_string();
                    }
                }
            }
        }
        if !self.message.is_empty() {
            ui.colored_label(if self.error { RED } else { ACCENT }, &self.message);
        }
        ui.add_space(4.);
        ui.label(
            RichText::new(t(
                "PhotoRec čte zdrojovou jednotku a ukládá výsledky do recup_dir.* ve zvolené složce. Obnovené soubory zkontroluj.",
                "PhotoRec reads the source device and saves results in recup_dir.* inside the chosen folder. Inspect recovered files before opening.",
            ))
            .size(12.)
            .color(MUTED),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mounts_are_unescaped_and_parsed() {
        let mounts =
            parse_mounts("/dev/sda1 / ext4 rw 0 0\n/dev/sdb1 /media/My\\040Disk vfat rw 0 0\n");
        assert_eq!(mounts.len(), 2);
        assert_eq!(mounts[1].source, "/dev/sdb1");
        assert_eq!(mounts[1].target, "/media/My Disk");
        assert_eq!(mounts[1].fstype, "vfat");
        assert_eq!(unescape_mount(r"/a\134b\011c"), "/a\\b\tc");
    }

    #[test]
    fn recovery_command_uses_the_selected_filter() {
        let images = recovery_args("/dev/sdb1", Path::new("/home/user/Recovered"), "images");
        assert_eq!(
            images,
            [
                "/log",
                "/d",
                "/home/user/Recovered",
                "/cmd",
                "/dev/sdb1",
                "fileopt,everything,disable,jpg,enable,png,enable,gif,enable,bmp,enable,tif,enable,cr2,enable,nef,enable,raw,enable,search"
            ]
        );
        let all = recovery_args("/dev/sdb1", Path::new("/out"), "all");
        assert_eq!(all[5], "fileopt,everything,enable,search");
        let quoted = shell_quote("/home/a b/it's/GhostTools");
        assert_eq!(quoted, "'/home/a b/it'\\''s/GhostTools'");
        let text = command_text("pkexec", Path::new("/usr/bin/photorec"), &all);
        assert!(text.starts_with("pkexec /usr/bin/photorec /log /d /out /cmd /dev/sdb1 "));
    }

    #[test]
    fn default_device_prefers_an_unmounted_partition() {
        let devices = [
            Device {
                name: "sda1".into(),
                mounts: vec![("/".into(), "ext4".into())],
                ..Default::default()
            },
            Device {
                name: "sdb1".into(),
                ..Default::default()
            },
        ];
        assert_eq!(pick_default(&devices), "/dev/sdb1");
        assert!(plausible_device("sdb1"));
        assert!(!plausible_device("zram0"));
        assert!(!plausible_device("loop0"));
    }

    #[test]
    fn same_filesystem_detects_mounted_target() {
        let tmp = tempfile::tempdir().unwrap();
        let device = Device {
            name: "sda1".into(),
            mounts: vec![(tmp.path().to_string_lossy().into_owned(), "ext4".into())],
            ..Default::default()
        };
        assert!(same_filesystem(&device, &tmp.path().join("new/child")));
        assert!(!same_filesystem(&Device::default(), tmp.path()));
    }
}
