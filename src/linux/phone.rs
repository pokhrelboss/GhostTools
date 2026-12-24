//! Phone transfer: LAN HTTP file sharing with QR pairing and live file list.
use super::{ACCENT, FIELD, LINE, MUTED, RED, TEXT, tr};
use eframe::egui::{self, Button, ComboBox, RichText, ScrollArea, Sense, Ui, pos2, vec2};
use percent_encoding::{NON_ALPHANUMERIC, percent_decode_str, utf8_percent_encode};
use ghosttools::system;
use std::{
    collections::{HashMap, HashSet},
    fs,
    io::{self, BufRead, BufReader, Read, Write},
    net::{IpAddr, Ipv4Addr, TcpListener, TcpStream},
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicUsize, Ordering::SeqCst},
    },
    thread,
    time::{Duration, Instant},
};

const TTL: Duration = Duration::from_secs(900);
/// Fixed TCP port for the LAN sharing server. Kept below the Linux ephemeral
/// range (32768-60999) and unassigned in the IANA registry so it does not
/// collide with outgoing connections or registered services.
pub const PORT: u16 = 27843;
const LIMIT: u64 = 2 * 1024 * 1024 * 1024;
const PAGE: &str = include_str!("../../ui/phone.html");

fn safe_name(name: &str) -> String {
    let mut new: String = name
        .chars()
        .take(120)
        .map(|c| {
            if c.is_control() || r#"\/:*?"<>|"#.contains(c) {
                '_'
            } else {
                c
            }
        })
        .collect();
    new = new.trim_matches([' ', '.']).to_string();
    if new.is_empty() {
        return "file".into();
    }
    let base = new
        .split('.')
        .next()
        .unwrap()
        .trim_end()
        .to_ascii_uppercase();
    if matches!(
        base.as_str(),
        "CON" | "AUX" | "NUL" | "PRN" | "CONIN$" | "CONOUT$"
    ) || (base.starts_with("COM") || base.starts_with("LPT")) && base.chars().count() == 4
    {
        new.insert(0, '_');
    }
    let lower = new.to_ascii_lowercase();
    if lower == "desktop.ini"
        || [".lnk", ".scf", ".url", ".library-ms", ".search-ms"]
            .iter()
            .any(|e| lower.ends_with(e))
    {
        new.push_str(".download");
    }
    new
}

fn commit(file: tempfile::NamedTempFile, folder: &Path, name: &str) -> io::Result<String> {
    let path = Path::new(name);
    let stem = path.file_stem().unwrap().to_string_lossy();
    let ext = path
        .extension()
        .map(|e| format!(".{}", e.to_string_lossy()))
        .unwrap_or_default();
    let mut temp = file;
    for i in 0..1000 {
        let next = if i == 0 {
            name.to_owned()
        } else {
            format!("{stem} ({i}){ext}")
        };
        match temp.persist_noclobber(folder.join(&next)) {
            Ok(_) => return Ok(next),
            Err(e) if e.error.kind() == io::ErrorKind::AlreadyExists => temp = e.file,
            Err(e) => return Err(e.error),
        }
    }
    Err(io::ErrorKind::AlreadyExists.into())
}

#[derive(Default)]
struct Activity {
    received: usize,
    sent: usize,
    last: String,
    failed: bool,
    used: u64,
    pending: usize,
}

// A link already visible on a phone must never start serving a different file.
#[derive(Default)]
struct Catalog {
    next: usize,
    revision: usize,
    files: Vec<(usize, PathBuf)>,
}
impl Catalog {
    fn replace(&mut self, files: &[PathBuf]) {
        let mut old: HashMap<_, _> = self.files.drain(..).map(|(id, p)| (p, id)).collect();
        for path in files {
            let id = old.remove(path).unwrap_or_else(|| {
                self.next += 1;
                self.next - 1
            });
            self.files.push((id, path.clone()));
        }
        self.revision += 1;
    }
}

struct State {
    host: String,
    prefix: String,
    folder: PathBuf,
    catalog: Mutex<Catalog>,
    text: Mutex<(String, String)>,
    expires: Mutex<Instant>,
    stop: AtomicBool,
    clients: AtomicUsize,
    activity: Mutex<Activity>,
}

impl State {
    fn open(&self) -> bool {
        !self.stop.load(SeqCst) && Instant::now() < *self.expires.lock().unwrap()
    }
    fn seconds(&self) -> u64 {
        self.expires
            .lock()
            .unwrap()
            .saturating_duration_since(Instant::now())
            .as_secs()
    }
    fn check(&self) -> io::Result<()> {
        if self.open() {
            Ok(())
        } else {
            Err(io::ErrorKind::ConnectionAborted.into())
        }
    }
    fn copy(&self, mut read: impl Read, mut write: impl Write, mut len: u64) -> io::Result<()> {
        let mut buffer = [0; 65536];
        while len > 0 {
            self.check()?;
            let n = read.read(&mut buffer[..len.min(65536) as usize])?;
            if n == 0 {
                return Err(io::ErrorKind::UnexpectedEof.into());
            }
            self.check()?;
            write.write_all(&buffer[..n])?;
            len -= n as u64;
        }
        self.check()
    }
}

struct Share {
    state: Arc<State>,
    url: String,
    qr: qrcode::QrCode,
}
impl Drop for Share {
    fn drop(&mut self) {
        self.state.stop.store(true, SeqCst);
    }
}
impl Share {
    fn prepare(host: String, folder: PathBuf, files: Vec<PathBuf>) -> Self {
        let prefix = format!("/{}/", uuid::Uuid::new_v4().simple());
        let url = format!("http://{host}{prefix}");
        let qr = qrcode::QrCode::new(url.as_bytes()).unwrap();
        let mut catalog = Catalog::default();
        catalog.replace(&files);
        let state = Arc::new(State {
            host,
            prefix,
            folder,
            catalog: Mutex::new(catalog),
            text: Default::default(),
            expires: Mutex::new(Instant::now() + TTL),
            stop: AtomicBool::new(false),
            clients: AtomicUsize::new(0),
            activity: Default::default(),
        });
        Self { state, url, qr }
    }
    fn start(ip: Ipv4Addr, folder: PathBuf, files: Vec<PathBuf>) -> io::Result<Self> {
        Self::start_on(ip, PORT, folder, files)
    }
    fn start_on(ip: Ipv4Addr, port: u16, folder: PathBuf, files: Vec<PathBuf>) -> io::Result<Self> {
        if !ip.is_private() && !ip.is_loopback() {
            return Err(io::ErrorKind::AddrNotAvailable.into());
        }
        fs::create_dir_all(&folder)?;
        // A previous share on the fixed port may still be shutting down.
        let mut last = None;
        let mut socket = None;
        for attempt in 0..20 {
            match TcpListener::bind((ip, port)) {
                Ok(s) => {
                    socket = Some(s);
                    break;
                }
                Err(e) if e.kind() == io::ErrorKind::AddrInUse && attempt < 19 => {
                    last = Some(e);
                    thread::sleep(Duration::from_millis(25));
                }
                Err(e) => return Err(e),
            }
        }
        let socket = match socket {
            Some(s) => s,
            None => {
                return Err(last.unwrap_or_else(|| {
                    io::Error::new(io::ErrorKind::AddrInUse, "Port is already in use")
                }));
            }
        };
        socket.set_nonblocking(true)?;
        let share = Self::prepare(socket.local_addr()?.to_string(), folder, files);
        let s = share.state.clone();
        thread::Builder::new()
            .name("GhostTools LAN".into())
            .spawn(move || {
                let mut idle = 40;
                while s.open() {
                    match socket.accept() {
                        Ok((stream, peer)) => {
                            idle = 2;
                            if !matches!(peer.ip(), IpAddr::V4(v) if v.is_private() || (ip.is_loopback() && v.is_loopback()))
                                || s.clients.load(SeqCst) >= 6
                            {
                                continue;
                            }
                            s.clients.fetch_add(1, SeqCst);
                            let state = s.clone();
                            if thread::Builder::new()
                                .spawn(move || {
                                    let _ = serve(stream, &state);
                                    state.clients.fetch_sub(1, SeqCst);
                                })
                                .is_err()
                            {
                                s.clients.fetch_sub(1, SeqCst);
                            }
                        }
                        Err(e) if e.kind() == io::ErrorKind::WouldBlock => {
                            thread::sleep(Duration::from_millis(idle));
                            idle = (idle + 2).min(40);
                        }
                        Err(_) => break,
                    }
                }
                s.stop.store(true, SeqCst);
            })?;
        Ok(share)
    }
}

fn headers(
    s: &mut TcpStream,
    status: &str,
    kind: &str,
    length: u64,
    extra: &str,
) -> io::Result<()> {
    write!(
        s,
        "HTTP/1.1 {status}\r\nConnection: close\r\nContent-Type: {kind}\r\nContent-Length: {length}\r\nCache-Control: no-store\r\nReferrer-Policy: no-referrer\r\nX-Content-Type-Options: nosniff\r\nContent-Security-Policy: default-src 'none'; script-src 'unsafe-inline'; style-src 'unsafe-inline'; connect-src 'self'; frame-ancestors 'none'; base-uri 'none'; form-action 'none'\r\n{extra}\r\n"
    )
}
fn reply(s: &mut TcpStream, status: &str, kind: &str, body: &str) -> io::Result<()> {
    headers(s, status, kind, body.len() as u64, "")?;
    s.write_all(body.as_bytes())
}
fn error(s: &mut TcpStream, status: &str) -> io::Result<()> {
    reply(s, status, "text/plain", status)
}

fn serve(mut stream: TcpStream, s: &State) -> io::Result<()> {
    stream.set_nonblocking(false)?;
    let timeout = Some(Duration::from_secs(12));
    stream.set_read_timeout(timeout)?;
    stream.set_write_timeout(timeout)?;
    let mut reader = BufReader::new(&stream);
    let mut raw = Vec::new();
    while !raw.ends_with(b"\r\n\r\n") {
        s.check()?;
        if raw.len() >= 16384 {
            return error(&mut stream, "431 Header too large");
        }
        let limit = (16384 - raw.len()) as u64;
        if reader.by_ref().take(limit).read_until(b'\n', &mut raw)? == 0 {
            return Ok(());
        }
    }
    let mut fields = [httparse::EMPTY_HEADER; 64];
    let mut request = httparse::Request::new(&mut fields);
    if !matches!(request.parse(&raw), Ok(httparse::Status::Complete(_))) {
        return error(&mut stream, "400 Bad Request");
    }
    let header = |key: &str| {
        request
            .headers
            .iter()
            .find(|h| h.name.eq_ignore_ascii_case(key))
            .and_then(|h| std::str::from_utf8(h.value).ok())
    };
    let path = request.path.unwrap_or("");
    if header("host") != Some(&s.host) || header("transfer-encoding").is_some() || !s.open() {
        return error(&mut stream, "403 Forbidden");
    }
    let Some(route) = path.strip_prefix(&s.prefix) else {
        return error(&mut stream, "404 Not Found");
    };
    match (request.method.unwrap_or(""), route) {
        ("GET", "") => reply(&mut stream, "200 OK", "text/html; charset=utf-8", PAGE),
        ("GET", "files") => {
            let catalog = s.catalog.lock().unwrap();
            let revision = catalog.revision;
            let changed = header("x-revision").and_then(|s| s.parse().ok()) != Some(revision);
            let files = changed.then(|| catalog.files.clone());
            drop(catalog);
            let list = files.map(|files| {
                files
                    .iter()
                    .filter_map(|(id, p)| {
                        let meta = p.metadata().ok()?;
                        meta.is_file().then(|| {
                            serde_json::json!({
                                "id": id, "name": p.file_name().unwrap().to_string_lossy(), "size": meta.len()
                            })
                        })
                    })
                    .collect::<Vec<_>>()
            });
            let text = s
                .host
                .starts_with("127.0.0.1:")
                .then(|| s.text.lock().unwrap().0.clone());
            let data = serde_json::json!({
                "files": list,
                "revision": revision,
                "seconds": s.seconds(),
                "portal": text
            });
            reply(&mut stream, "200 OK", "application/json", &data.to_string())
        }
        ("GET", r) if r.starts_with("file/") => {
            let path = r[5..].parse::<usize>().ok().and_then(|id| {
                s.catalog
                    .lock()
                    .unwrap()
                    .files
                    .iter()
                    .find(|f| f.0 == id)
                    .map(|f| f.1.clone())
            });
            let Some(p) = path else {
                return error(&mut stream, "404 Not Found");
            };
            let Ok(file) = fs::File::open(&p) else {
                return error(&mut stream, "404 Not Found");
            };
            let meta = file.metadata()?;
            if !meta.is_file() {
                return error(&mut stream, "404 Not Found");
            }
            let name = p.file_name().unwrap().to_string_lossy();
            let fallback: String = name
                .chars()
                .map(|c| {
                    if c.is_ascii_alphanumeric() || ".-_ ".contains(c) {
                        c
                    } else {
                        '_'
                    }
                })
                .collect();
            let extra = format!(
                "Content-Disposition: attachment; filename=\"{fallback}\"; filename*=UTF-8''{}\r\n",
                utf8_percent_encode(&name, NON_ALPHANUMERIC)
            );
            headers(
                &mut stream,
                "200 OK",
                "application/octet-stream",
                meta.len(),
                &extra,
            )?;
            let result = s.copy(file, &mut stream, meta.len());
            let mut a = s.activity.lock().unwrap();
            a.last = name.to_string();
            a.failed = result.is_err();
            if result.is_ok() {
                a.sent += 1
            }
            result
        }
        ("POST", "note") if s.host.starts_with("127.0.0.1:") && header("x-ghosttools") == Some("1") => {
            let Some(len) = header("content-length")
                .and_then(|n| n.parse::<usize>().ok())
                .filter(|n| *n <= 65536)
            else {
                return error(&mut stream, "413 Too Large");
            };
            let mut data = vec![0; len];
            reader.read_exact(&mut data)?;
            s.text.lock().unwrap().1 = String::from_utf8_lossy(&data).into();
            reply(&mut stream, "200 OK", "text/plain", "ok")
        }
        ("POST", r) if r.starts_with("upload/") => {
            if header("x-ghosttools") != Some("1")
                || header("origin").is_some_and(|o| o != format!("http://{}", s.host))
            {
                return error(&mut stream, "403 Forbidden");
            }
            let Some(len) = header("content-length").and_then(|n| n.parse::<u64>().ok()) else {
                return error(&mut stream, "411 Length Required");
            };
            let Ok(name) = percent_decode_str(&r[7..]).decode_utf8() else {
                return error(&mut stream, "400 Bad Request");
            };
            if name.is_empty() || name.contains(['\\', '/']) || name == ".." || name == "." {
                return error(&mut stream, "400 Bad Request");
            }
            let name = safe_name(&name);
            {
                let mut a = s.activity.lock().unwrap();
                if len > LIMIT || a.used + len > 4 * LIMIT || a.received + a.pending >= 1000 {
                    drop(a);
                    return error(&mut stream, "413 Too Large");
                }
                a.used += len;
                a.pending += 1;
            }
            let result = (|| {
                let mut temp = tempfile::NamedTempFile::new_in(&s.folder)?;
                s.copy(&mut reader, &mut temp, len)?;
                temp.flush()?;
                s.check()?;
                commit(temp, &s.folder, &name)
            })();
            let mut a = s.activity.lock().unwrap();
            a.failed = result.is_err();
            a.pending -= 1;
            match result {
                Ok(saved) => {
                    a.received += 1;
                    a.last = saved.clone();
                    drop(a);
                    reply(
                        &mut stream,
                        "201 Created",
                        "application/json",
                        &serde_json::json!({"name": saved}).to_string(),
                    )
                }
                Err(_) => {
                    a.last = name;
                    a.used -= len;
                    drop(a);
                    error(&mut stream, "500 Transfer failed")
                }
            }
        }
        _ => error(&mut stream, "404 Not Found"),
    }
}

pub(super) fn paint_code(ui: &Ui, r: egui::Rect, qr: &qrcode::QrCode) {
    let pixels = ui.ctx().pixels_per_point();
    let n = qr.width();
    let size = (r.width() * pixels / (n + 8) as f32).floor().max(1.) / pixels;
    let offset = (r.left() + (r.width() - (n + 8) as f32 * size) / 2., r.top());
    let start = pos2(
        (offset.0 * pixels).round() / pixels,
        (offset.1 * pixels).round() / pixels,
    );
    ui.painter().rect_filled(
        egui::Rect::from_min_size(start, egui::Vec2::splat((n + 8) as f32 * size)),
        5,
        egui::Color32::WHITE,
    );
    for y in 0..n {
        for x in 0..n {
            if qr[(x, y)] == qrcode::Color::Dark {
                let origin = start + vec2((x + 4) as f32 * size, (y + 4) as f32 * size);
                ui.painter().rect_filled(
                    egui::Rect::from_min_size(origin, egui::Vec2::splat(size)),
                    0,
                    egui::Color32::BLACK,
                );
            }
        }
    }
}

pub(super) fn lan_devices(preferred: &str) -> (Vec<(String, String)>, String) {
    let mut ip = preferred.to_owned();
    let mut devices: Vec<(String, String)> = Vec::new();
    for nic in if_addrs::get_if_addrs().unwrap_or_default() {
        if let IpAddr::V4(addr) = nic.ip()
            && addr.is_private()
            && nic.is_oper_up()
        {
            let id = addr.to_string();
            if !devices.iter().any(|(i, _)| i == &id) {
                devices.push((id.clone(), format!("{id} · {}", nic.name)));
            }
        }
    }
    devices.sort_by_key(|(ip, name)| {
        let name = name.to_ascii_lowercase();
        (
            [
                "virtual", "vpn", "vmware", "tailscale", "docker", "· br-", "· virbr", "· veth",
                "· zt", "· tun", "· wg",
            ]
                .iter()
                .any(|s| name.contains(s)),
            !ip.starts_with("192.168."),
        )
    });
    if !devices.iter().any(|(i, _)| i == &ip) {
        ip = devices.first().map(|d| d.0.clone()).unwrap_or_default();
    }
    (devices, ip)
}

fn reset_timer_clicked(
    ui: &mut Ui,
    width: f32,
    t: &impl Fn(&'static str, &'static str) -> &'static str,
) -> bool {
    ui.add_space(4.);
    ui.horizontal(|ui| ui.add(
        Button::new(t("Obnovit čas na 15 minut", "Reset timer to 15 minutes"))
            .min_size(vec2(width, 34.)),
    )).inner
    .clicked()
}

#[derive(Default)]
pub struct Panel {
    devices: Vec<(String, String)>,
    ip: String,
    scanned: bool,
    files: Vec<PathBuf>,
    share: Option<Share>,
    background: bool,
    message: String,
    shown: bool,
}

impl Panel {
    pub fn sharing(&self) -> bool {
        self.share.is_some()
    }

    pub fn expire(&mut self, en: bool) {
        if self.share.as_ref().is_some_and(|s| !s.state.open()) {
            self.share = None;
            self.message = tr(en, "Přenos skončil.", "Session ended.").into();
        }
    }

    /// Called when another tool is open: keep sharing only when the user asked.
    pub fn idle(&mut self) {
        if !self.shown && self.sharing() && !self.background {
            self.share = None;
        }
        self.shown = false;
    }

    fn scan(&mut self, preferred: &str) {
        let (devices, ip) = lan_devices(preferred);
        self.devices = devices;
        self.ip = ip;
        self.scanned = true;
    }

    fn sync_files(&self) {
        if let Some(share) = &self.share {
            share.state.catalog.lock().unwrap().replace(&self.files);
        }
    }

    fn extend(&mut self, files: Vec<PathBuf>) {
        if files.is_empty() {
            return;
        }
        let mut seen: HashSet<_> = self.files.iter().cloned().collect();
        let before = self.files.len();
        self.files.extend(
            files
                .into_iter()
                .filter(|f| seen.insert(f.clone()) && f.is_file()),
        );
        if self.files.len() != before {
            self.sync_files();
            self.message.clear();
        }
    }

    fn add_ui(&mut self, ui: &mut Ui, en: bool) {
        let mut files: Vec<PathBuf> = ui.ctx().input(|i| {
            i.raw
                .dropped_files
                .iter()
                .filter_map(|f| f.path.clone())
                .collect()
        });
        let clicked = ui.horizontal(|ui| ui
            .add(
                Button::new(tr(en, "+ Přidat soubory z PC", "+ Add files from PC"))
                    .min_size(vec2(ui.available_width(), 34.)),
            )).inner
            .clicked();
        if clicked {
            files.extend(rfd::FileDialog::new().pick_files().unwrap_or_default());
        }
        self.extend(files);
    }

    fn list_ui(&mut self, ui: &mut Ui, en: bool) {
        if self.files.is_empty() {
            return;
        }
        let width = ui.available_width();
        ui.horizontal(|ui| {
            ui.colored_label(
                ACCENT,
                format!(
                    "{} · {}",
                    tr(en, "Pro telefon", "For phone"),
                    self.files.len()
                ),
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.button(tr(en, "Odebrat vše", "Remove all")).clicked() {
                    self.files.clear();
                    self.sync_files();
                }
            });
        });
        let mut remove = None;
        ScrollArea::vertical()
            .id_salt("phone-files")
            .max_height(180.)
            .show(ui, |ui| {
                for (i, f) in self.files.iter().enumerate() {
                    ui.horizontal(|ui| {
                        let name = f.file_name().unwrap_or_default().to_string_lossy();
                        ui.add(egui::Label::new(RichText::new(name).color(TEXT)).truncate())
                            .on_hover_text(f.display().to_string());
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui.button("×").clicked() {
                                remove = Some(i);
                            }
                        });
                    });
                }
            });
        if let Some(i) = remove {
            self.files.remove(i);
            self.sync_files();
        }
        let _ = width;
    }

    pub fn ui(
        &mut self,
        ui: &mut Ui,
        en: bool,
        folder: &Path,
        preferred_ip: &mut String,
        notice: &mut String,
    ) {
        let t = |cs: &'static str, e: &'static str| tr(en, cs, e);
        self.shown = true;
        let width = ui.available_width();
        if self.share.is_some() {
            ui.ctx().request_repaint_after(Duration::from_millis(500));
            let mut stop = false;
            let mut copied_link = false;
            let mut open_folder = false;
            {
                let share = self.share.as_ref().unwrap();
                let state = share.state.clone();
                let url = share.url.clone();
                let secs = state.seconds();
                let size = (width * 0.42).clamp(150., 235.);
                let activity = state.activity.lock().unwrap();
                let received = activity.received;
                let sent = activity.sent;
                let last = activity.last.clone();
                let failed = activity.failed;
                let pending = activity.pending;
                let folder = state.folder.clone();
                drop(activity);
                ui.horizontal_top(|ui| {
                    let (qr_rect, _) = ui.allocate_exact_size(vec2(size, size), Sense::hover());
                    paint_code(ui, qr_rect, &share.qr);
                    ui.add_space(10.);
                    ui.vertical(|ui| {
                        ui.label(
                            RichText::new(format!(
                                "{}  ·  {:02}:{:02}{}",
                                t("Sdílení", "Sharing"),
                                secs / 60,
                                secs % 60,
                                if pending > 0 { "  …" } else { "" }
                            ))
                            .color(ACCENT)
                            .strong(),
                        );
                        if ui.button(t("Kopírovat odkaz", "Copy link")).clicked() {
                            copied_link = true;
                        }
                        if ui.button(t("Přijaté soubory", "Received files")).clicked() {
                            open_folder = true;
                        }
                        if ui.horizontal(|ui| ui
                            .add(Button::new(
                                RichText::new(t("Ukončit", "Stop sharing")).color(super::BG).family(super::bold_family()),
                            ).fill(super::ACCENT))).inner
                            .clicked()
                        {
                            stop = true;
                        }
                        ui.label(format!(
                            "{} {}   ·   {} {}",
                            t("Přijato", "Received"),
                            received,
                            t("Odesláno", "Sent"),
                            sent
                        ));
                        if !last.is_empty() {
                            ui.colored_label(
                                if failed { RED } else { ACCENT },
                                format!(
                                    "{}  {}",
                                    if failed { t("Chyba", "Failed") } else { "✓" },
                                    last
                                ),
                            );
                        }
                    });
                });
                if reset_timer_clicked(ui, width, &t) && state.open() {
                    *state.expires.lock().unwrap() = Instant::now() + TTL;
                }
                if copied_link {
                    ui.ctx().copy_text(url);
                    self.message = t("Odkaz zkopírován", "Link copied").into();
                }
                if open_folder && let Err(e) = system::explore(&folder, false) {
                    *notice = e;
                }
            }
            if stop {
                self.share = None;
                return;
            }
            if !self.message.is_empty() {
                ui.colored_label(ACCENT, &self.message);
            }
            self.add_ui(ui, en);
            ui.checkbox(
                &mut self.background,
                t(
                    "Přenášet i při přepnutí nebo minimalizaci",
                    "Keep sharing when switching tools or minimizing",
                ),
            );
            self.list_ui(ui, en);
            ui.add_space(4.);
            ui.label(
                RichText::new(t(
                    "Načti QR na telefonu. Výběr se aktualizuje sám. Odebrání zablokuje nová stažení.",
                    "Scan the QR on your phone. The list updates automatically. Removing a file blocks new downloads.",
                ))
                .size(12.)
                .color(MUTED),
            );
            return;
        }
        if !self.scanned {
            self.scan(preferred_ip);
        }
        ui.horizontal(|ui| {
            if self.devices.is_empty() {
                ui.colored_label(RED, t("Chybí místní síť", "No local network"));
            } else {
                let before = self.ip.clone();
                let selected = self
                    .devices
                    .iter()
                    .find(|(id, _)| id == &self.ip)
                    .map(|(_, name)| name.clone())
                    .unwrap_or_else(|| self.ip.clone());
                ComboBox::from_id_salt("phone-lan")
                    .width(ui.available_width() - 110.)
                    .selected_text(selected)
                    .show_ui(ui, |ui| {
                        for (id, name) in &self.devices {
                            ui.selectable_value(&mut self.ip, id.clone(), name);
                        }
                    });
                if before != self.ip {
                    *preferred_ip = self.ip.clone();
                }
            }
            if ui.button(t("Obnovit", "Refresh")).clicked() {
                self.scanned = false;
                self.message.clear();
            }
        });
        ui.add_space(6.);
        self.add_ui(ui, en);
        if self.files.is_empty() {
            ui.label(
                RichText::new(t(
                    "Pro příjem z telefonu stačí spustit sdílení.",
                    "To receive from your phone, just start sharing.",
                ))
                .size(12.)
                .color(MUTED),
            );
        }
        ui.add_space(6.);
        if ui.horizontal(|ui| ui
            .add_enabled(
                !self.devices.is_empty(),
                Button::new(
                    RichText::new(t("Spustit sdílení · 15 min", "Start sharing · 15 min")).color(super::BG).family(super::bold_family()),
                ).fill(super::ACCENT)
                .min_size(vec2(width, 38.)),
            )).inner
            .clicked()
            && let Ok(ip) = self.ip.parse()
        {
            match Share::start(ip, folder.to_path_buf(), self.files.clone()) {
                Ok(s) => {
                    *preferred_ip = self.ip.clone();
                    self.share = Some(s);
                    self.message.clear();
                    ui.ctx().request_repaint();
                }
                Err(e) => {
                    *notice = format!(
                        "{}  {e}",
                        t("Sdílení nelze spustit.", "Could not start sharing.")
                    )
                }
            }
        }
        let hint = t(
            "Telefon i PC připoj ke stejné důvěryhodné síti. Přenos je nešifrovaný. Kdo má odkaz, může posílat soubory a stahovat výběr. Port {port} musí být povolený v bráně firewall.",
            "Use the same trusted network. Transfers are unencrypted. Anyone with the link can upload and download selected files. Port {port} must be open in your firewall.",
        )
        .replace("{port}", &PORT.to_string());
        ui.label(RichText::new(hint).size(12.).color(MUTED));
        ui.add_space(4.);
        self.list_ui(ui, en);
        if folder.is_dir()
            && ui
                .add(Button::new(t(
                    "Otevřít přijaté soubory",
                    "Open received files",
                )))
                .clicked()
            && let Err(e) = system::explore(folder, false)
        {
            *notice = e;
        }
        if folder.is_dir() {
            ui.label(
                RichText::new(folder.display().to_string())
                    .size(12.)
                    .color(MUTED),
            );
        }
        if !self.message.is_empty() {
            ui.colored_label(ACCENT, &self.message);
        }
        let _ = (FIELD, LINE);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Value as V;

    fn exchange(host: &str, msg: &str, body: &[u8]) -> Vec<u8> {
        let mut c = TcpStream::connect(host).unwrap();
        c.set_read_timeout(Some(Duration::from_secs(3))).unwrap();
        c.write_all(msg.as_bytes()).unwrap();
        c.write_all(body).unwrap();
        c.shutdown(std::net::Shutdown::Write).unwrap();
        let mut bytes = Vec::new();
        c.read_to_end(&mut bytes).unwrap();
        bytes
    }
    fn request(s: &State, method: &str, route: &str, body: &[u8]) -> Vec<u8> {
        exchange(
            &s.host,
            &format!(
                "{method} {}{route} HTTP/1.1\r\nHost: {}\r\nOrigin: http://{}\r\nX-GhostTools: 1\r\nContent-Length: {}\r\n\r\n",
                s.prefix,
                s.host,
                s.host,
                body.len()
            ),
            body,
        )
    }
    fn content(data: &[u8]) -> &[u8] {
        &data[data.windows(4).position(|w| w == b"\r\n\r\n").unwrap() + 4..]
    }

    #[test]
    fn phone_roundtrip() {
        let root = tempfile::tempdir().unwrap();
        let out = root.path().join("Phone");
        let file = root.path().join("Čaj & žluť.png");
        let bytes = (0..179200).map(|k| k as u8).collect::<Vec<_>>();
        fs::write(&file, &bytes).unwrap();
        let share = Share::start_on(Ipv4Addr::LOCALHOST, 0, out.clone(), vec![file]).unwrap();
        let s = &share.state;
        assert_eq!(content(&request(s, "GET", "", &[])), PAGE.as_bytes());
        let data: V = serde_json::from_slice(content(&request(s, "GET", "files", &[]))).unwrap();
        assert_eq!(data["files"][0]["name"], "Čaj & žluť.png");
        assert_eq!(content(&request(s, "GET", "file/0", &[])), bytes);
        let route = format!(
            "upload/{}",
            utf8_percent_encode("Příjem 🧡.jpg", NON_ALPHANUMERIC)
        );
        assert!(request(s, "POST", &route, &bytes).starts_with(b"HTTP/1.1 201"));
        assert!(request(s, "POST", &route, b"two").starts_with(b"HTTP/1.1 201"));
        assert_eq!(fs::read(out.join("Příjem 🧡.jpg")).unwrap(), bytes);
        assert_eq!(fs::read(out.join("Příjem 🧡 (1).jpg")).unwrap(), b"two");
        assert_eq!(s.activity.lock().unwrap().received, 2);
        assert_eq!(s.activity.lock().unwrap().sent, 1);
        let state = s.clone();
        drop(share);
        assert!(!state.open());
    }

    #[test]
    fn parallel_uploads_with_matching_names_do_not_overwrite() {
        let root = tempfile::tempdir().unwrap();
        let share = Share::start_on(Ipv4Addr::LOCALHOST, 0, root.path().into(), vec![]).unwrap();
        let s = &share.state;
        thread::scope(|scope| {
            for bytes in [b"one", b"two"] {
                scope.spawn(move || {
                    assert!(
                        request(s, "POST", "upload/demo.txt", bytes).starts_with(b"HTTP/1.1 201")
                    );
                });
            }
        });
        let mut results = fs::read_dir(root.path())
            .unwrap()
            .map(|entry| fs::read(entry.unwrap().path()).unwrap())
            .collect::<Vec<_>>();
        results.sort();
        assert_eq!(results, [b"one", b"two"]);
        let a = s.activity.lock().unwrap();
        assert_eq!((a.received, a.pending), (2, 0));
    }

    #[test]
    fn phone_rejects_bad_requests_and_incomplete_uploads() {
        let root = tempfile::tempdir().unwrap();
        let share =
            Share::start_on(Ipv4Addr::LOCALHOST, 0, root.path().to_path_buf(), vec![]).unwrap();
        let s = &share.state;
        let host = &s.host;
        let token = &s.prefix;
        for (req, code) in [
            (format!("GET /invalid/files HTTP/1.1\r\nHost: {host}"), 404),
            (format!("GET {token}files HTTP/1.1\r\nHost: other"), 403),
            (
                format!("POST {token}upload/x HTTP/1.1\r\nHost: {host}\r\nContent-Length: 0"),
                403,
            ),
            (
                format!(
                    "POST {token}upload/x HTTP/1.1\r\nHost: {host}\r\nX-GhostTools: 1\r\nContent-Length: 9\r\nOrigin: http://other"
                ),
                403,
            ),
            (
                format!(
                    "POST {token}upload/x HTTP/1.1\r\nHost: {host}\r\nX-GhostTools: 1\r\nContent-Length: 99999999999"
                ),
                413,
            ),
            (
                format!(
                    "POST {token}upload/x HTTP/1.1\r\nHost: {host}\r\nX-GhostTools: 1\r\nContent-Length: 9"
                ),
                500,
            ),
        ] {
            let reply = exchange(host, &format!("{req}\r\n\r\n"), b"");
            assert!(
                reply.starts_with(format!("HTTP/1.1 {code}").as_bytes()),
                "{}",
                String::from_utf8_lossy(&reply)
            );
        }
        for route in ["upload/..%2Ffile", "upload/%5Cfile", "upload/.."] {
            assert!(request(s, "POST", route, b"").starts_with(b"HTTP/1.1 400"))
        }
        assert!(request(s, "GET", "file/0", &[]).starts_with(b"HTTP/1.1 404"));
        assert_eq!(root.path().read_dir().unwrap().count(), 0);
        assert_eq!(safe_name("NUL.txt"), "_NUL.txt");
        assert_eq!(safe_name("A:stream"), "A_stream");
        assert_eq!(safe_name("test.lnk"), "test.lnk.download");
    }
}
