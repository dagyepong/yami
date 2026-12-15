// Телефон (модуль yami-connect, протокол KDE Connect): шелл только рисует и просит. Нить держит
// подписку на сокет службы ($XDG_RUNTIME_DIR/yami-connect.sock, команда watch) и шлёт состояние
// целиком (Msg::Phone) при каждом его изменении; сокета нет — ждёт его появления через inotify, без
// опроса. Здесь же модуль бара `phone`, всплывашка `phone` и виджет `phone`; вкладка — phonetab.rs.
// Кнопки всплывашки и виджета — из настроек (`phoneButtons`, `phoneWidget`): встроенные (`BUTTONS`)
// и свои (`phoneCustom`: подпись, значок, команда для sh -c с YAMI_PHONE = id устройства).

use crate::app::{App, Msg, State};
use crate::font::{PX, PX24};
use crate::gfx::{C, R};
use crate::ui::{Act, Cur, Tone, Ui};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::time::{Duration, Instant};

/// своя кнопка телефона (настройки → телефон)
#[derive(Serialize, Deserialize, Default, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct PhoneBtn {
    pub name: String,
    /// значок из `ICONS`
    pub icon: String,
    /// команда для sh -c; в окружении YAMI_PHONE (id устройства) и YAMI_PHONE_NAME
    pub cmd: String,
}

/// встроенные кнопки: id (Act::Phone), подпись, значок
pub const BUTTONS: &[(&str, &str, &str)] = &[
    ("send", "отправить файлы", "send"),
    ("clip", "отправить буфер", "copy"),
    ("ring", "найти телефон", "bell"),
    ("browse", "файлы телефона", "folder"),
    ("link", "ссылку из буфера", "link"),
    ("ping", "пинг", "phone"),
    ("play-pause", "пауза / играть", "play"),
    ("previous", "прошлый трек", "prev"),
    ("next-track", "следующий трек", "next"),
    ("notes-clear", "смахнуть уведомления", "bellx"),
    ("settings", "настройки телефона", "gear"),
];
/// значки своих кнопок
pub const ICONS: &[&str] = &["bolt", "term", "lock", "screen", "moon", "sun", "music", "camera", "link", "send", "folder", "bell", "power", "keys", "text", "phone"];
/// кнопок во всплывашке, не больше (три ряда по две)
pub const MAX_POPUP: usize = 6;
/// кнопок в виджете, не больше
pub const MAX_WIDGET: usize = 4;
/// своих кнопок, не больше
pub const MAX_CUSTOM: usize = 8;

/// кнопки из файла: только известные и свои, что есть, без повторов, не больше ряда
pub fn sanitize(s: &mut crate::config::Settings) {
    s.phone_custom.truncate(MAX_CUSTOM);
    for b in &mut s.phone_custom {
        b.name.retain(|c| !c.is_control());
        b.name = b.name.chars().take(32).collect();
        b.cmd.retain(|c| c != '\0');
        if !ICONS.contains(&b.icon.as_str()) {
            b.icon = ICONS[0].into();
        }
    }
    let n = s.phone_custom.len();
    let ok = |id: &str| BUTTONS.iter().any(|b| b.0 == id) || id.strip_prefix("c:").and_then(|i| i.parse::<usize>().ok()).is_some_and(|i| i < n);
    for (list, max) in [(&mut s.phone_buttons, MAX_POPUP), (&mut s.phone_widget, MAX_WIDGET)] {
        let mut seen = std::collections::HashSet::new();
        list.retain(|id| ok(id) && seen.insert(id.clone()));
        list.truncate(max);
    }
}

/// кнопка по id для устройства d: подпись, значок, можно ли нажать, действие
pub fn button(st: &State, d: &PDev, id: &str) -> Option<(String, &'static str, bool, Act)> {
    if let Some(i) = id.strip_prefix("c:").and_then(|i| i.parse::<usize>().ok()) {
        let b = st.set.phone_custom.get(i)?;
        let icon = ICONS.iter().find(|x| **x == b.icon).copied().unwrap_or(ICONS[0]);
        let name = if b.name.is_empty() { b.cmd.chars().take(24).collect() } else { b.name.clone() };
        return Some((name, icon, !b.cmd.trim().is_empty(), Act::PhoneRun(i)));
    }
    let &(id, label, icon) = BUTTONS.iter().find(|b| b.0 == id)?;
    let media = d.media.as_ref().is_some_and(|m| !m.title.is_empty());
    let (label, icon, on) = match id {
        "send" => (label, icon, d.can.share),
        "clip" => (label, icon, d.can.clip),
        "ring" => (label, icon, d.can.ring),
        // смонтированы — та же кнопка отключает
        "browse" if d.mount.is_some() => ("отключить файлы", icon, true),
        "browse" => (label, icon, d.can.browse),
        "link" => (label, icon, d.can.share),
        "play-pause" => (label, if d.media.as_ref().is_some_and(|m| m.playing) { "pause" } else { icon }, media),
        "previous" | "next-track" => (label, icon, media),
        "notes-clear" => (label, icon, d.notes.iter().any(|n| n.clearable)),
        _ => (label, icon, true),
    };
    Some((label.to_string(), icon, on, Act::Phone(id)))
}

/// подпись кнопки для настроек (без устройства; переводит тот, кто рисует)
pub fn button_name(st: &State, id: &str) -> String {
    if let Some(i) = id.strip_prefix("c:").and_then(|i| i.parse::<usize>().ok()) {
        return st.set.phone_custom.get(i).map(|b| if b.name.is_empty() { b.cmd.chars().take(24).collect() } else { b.name.clone() }).unwrap_or_default();
    }
    BUTTONS.iter().find(|b| b.0 == id).map(|b| b.1.to_string()).unwrap_or_default()
}

#[derive(Deserialize, Default, Clone, Debug)]
#[serde(default)]
pub struct PState {
    pub id: String,
    pub name: String,
    pub port: u16,
    pub firewall: Option<String>,
    pub devices: Vec<PDev>,
    pub transfers: Vec<PXfer>,
}

#[derive(Deserialize, Default, Clone, Debug)]
#[serde(default)]
pub struct PDev {
    pub id: String,
    pub name: String,
    #[serde(rename = "type")]
    pub kind: String,
    pub paired: bool,
    pub online: bool,
    pub addr: Option<String>,
    pub pairing: String,
    pub code: String,
    pub battery: Option<PBat>,
    pub signal: Option<PSig>,
    pub call: Option<PCall>,
    pub notes: Vec<PNote>,
    pub media: Option<PMedia>,
    pub mount: Option<String>,
    pub can: PCan,
}

#[derive(Deserialize, Default, Clone, Copy, Debug)]
#[serde(default)]
pub struct PBat {
    pub charge: i64,
    pub charging: bool,
}

#[derive(Deserialize, Default, Clone, Debug)]
#[serde(default)]
pub struct PSig {
    #[serde(rename = "type")]
    pub kind: String,
    pub strength: i64,
}

#[derive(Deserialize, Default, Clone, Debug)]
#[serde(default)]
pub struct PCall {
    pub event: String,
    pub who: String,
}

#[derive(Deserialize, Default, Clone, Debug)]
#[serde(default)]
pub struct PNote {
    pub key: String,
    pub app: String,
    pub title: String,
    pub text: String,
    pub time: i64,
    pub reply: bool,
    pub actions: Vec<String>,
    pub clearable: bool,
    pub icon: Option<String>,
}

#[derive(Deserialize, Default, Clone, Debug)]
#[serde(default)]
pub struct PMedia {
    pub player: String,
    pub title: String,
    pub artist: String,
    pub album: String,
    pub playing: bool,
    pub pos: i64,
    pub length: i64,
    pub volume: i64,
    pub players: i64,
}

#[derive(Deserialize, Default, Clone, Copy, Debug)]
#[serde(default)]
pub struct PCan {
    pub ring: bool,
    pub browse: bool,
    pub share: bool,
    pub clip: bool,
    pub media: bool,
}

#[derive(Deserialize, Default, Clone, Debug)]
#[serde(default)]
pub struct PXfer {
    pub id: u64,
    pub dev: String,
    pub name: String,
    pub incoming: bool,
    pub done: u64,
    pub total: u64,
    pub state: String,
    pub error: String,
    pub path: Option<String>,
}

/// всё о телефоне в состоянии шелла
#[derive(Default)]
pub struct Phone {
    /// служба отвечает (подписка жива)
    pub up: bool,
    pub s: PState,
    /// когда пришло состояние: позиция трека идёт от него
    pub at: Option<Instant>,
    /// какое устройство показывать (сопряжённых может быть несколько)
    pub pick: String,
    /// последняя ошибка команды и когда
    pub err: String,
    pub err_at: Option<Instant>,
    /// настройки службы (connect.json) для вкладки; читаются при её открытии и после правки
    pub cfg: Value,
    pub name_f: crate::ui::Field,
    pub dir_f: crate::ui::Field,
    pub addr_f: crate::ui::Field,
    pub mute_f: crate::ui::Field,
    pub cmd_name_f: crate::ui::Field,
    pub cmd_f: crate::ui::Field,
    /// новая своя кнопка: подпись, команда, значок (номер в ICONS)
    pub btn_name_f: crate::ui::Field,
    pub btn_cmd_f: crate::ui::Field,
    pub btn_icon: usize,
}

impl Phone {
    /// устройство для показа: выбранное, иначе просящее сопряжения, сопряжённое на связи, любое сопряжённое
    pub fn dev(&self) -> Option<&PDev> {
        let d = &self.s.devices;
        d.iter()
            .find(|x| x.id == self.pick && (x.paired || !x.pairing.is_empty()))
            .or_else(|| d.iter().find(|x| x.pairing == "incoming"))
            .or_else(|| d.iter().find(|x| x.paired && x.online))
            .or_else(|| d.iter().find(|x| x.paired))
    }

    pub fn paired(&self) -> impl Iterator<Item = &PDev> {
        self.s.devices.iter().filter(|d| d.paired)
    }
}

fn sock() -> PathBuf {
    crate::ipc::path().with_file_name("yami-connect.sock")
}

/// нить подписки: связь со службой; нет сокета — ждать его создания в XDG_RUNTIME_DIR (inotify);
/// если остался «мёртвый» файл сокета после падения службы — экспоненциальный backoff до 30 с
pub fn spawn(tx: calloop::channel::Sender<Msg>) {
    let _ = std::thread::Builder::new().name("phone".into()).spawn(move || {
        let mut backoff_ms = 150u64;
        loop {
            if let Ok(s) = UnixStream::connect(sock()) {
                if let Ok(mut w) = s.try_clone() {
                    if writeln!(w, "{}", json!({"cmd": "watch"})).is_ok() {
                        for line in BufReader::new(s).lines() {
                            let Ok(line) = line else { break };
                            let Ok(st) = serde_json::from_str::<PState>(&line) else { continue };
                            if tx.send(Msg::Phone(Some(Box::new(st)))).is_err() {
                                return;
                            }
                        }
                    }
                }
                if tx.send(Msg::Phone(None)).is_err() {
                    return;
                }
            } else if sock().exists() {
                // файл сокета есть, но никто не слушает (ECONNREFUSED) — не крутим inotify 7 раз/с
                std::thread::sleep(Duration::from_millis(backoff_ms));
                backoff_ms = (backoff_ms * 2).min(30_000);
                continue;
            }
            backoff_ms = 150;
            wait_socket();
        }
    });
}

/// ждать, пока появится сокет службы (или минуту: служба могла не создать его вовсе)
fn wait_socket() {
    let Some(dir) = sock().parent().map(|p| p.to_path_buf()) else { return };
    let Ok(c) = std::ffi::CString::new(dir.as_os_str().as_encoded_bytes()) else { return };
    // SAFETY: inotify на свою папку; дескриптор закрывается здесь же
    unsafe {
        let fd = libc::inotify_init1(libc::IN_CLOEXEC | libc::IN_NONBLOCK);
        if fd < 0 {
            std::thread::sleep(Duration::from_secs(30));
            return;
        }
        libc::inotify_add_watch(fd, c.as_ptr(), libc::IN_CREATE | libc::IN_MOVED_TO);
        // сокет мог появиться между попыткой и подпиской
        if !sock().exists() {
            let mut p = libc::pollfd { fd, events: libc::POLLIN, revents: 0 };
            let mut buf = [0u8; 4096];
            let until = Instant::now() + Duration::from_secs(600);
            while Instant::now() < until && !sock().exists() {
                let r = libc::poll(&mut p, 1, 60_000);
                if r > 0 {
                    if (p.revents & (libc::POLLERR | libc::POLLNVAL | libc::POLLHUP)) != 0 {
                        break;
                    }
                    if (p.revents & libc::POLLIN) != 0 {
                        while libc::read(fd, buf.as_mut_ptr().cast(), buf.len()) > 0 {}
                    }
                }
            }
        }
        libc::close(fd);
    }
    std::thread::sleep(Duration::from_millis(150));
}

/// одна команда службе; ответ с ошибкой — строкой
pub fn call(cmd: &Value) -> Result<(), String> {
    let mut s = UnixStream::connect(sock()).map_err(|_| crate::i18n::tr("служба yami-connect не запущена").to_string())?;
    let _ = s.set_read_timeout(Some(Duration::from_secs(35)));
    writeln!(s, "{cmd}").map_err(|e| e.to_string())?;
    let mut line = String::new();
    BufReader::new(s).read_line(&mut line).map_err(|e| e.to_string())?;
    let v: Value = serde_json::from_str(&line).map_err(|e| e.to_string())?;
    if v["ok"].as_bool() == Some(true) {
        Ok(())
    } else {
        Err(v["error"].as_str().unwrap_or("?").to_string())
    }
}

/// connect.json: настройки службы (шелл правит ключ и просит службу перечитать)
pub fn cfg_path() -> PathBuf {
    crate::config::config_dir().join("yami/connect.json")
}

pub fn cfg_load() -> Value {
    std::fs::read_to_string(cfg_path()).ok().and_then(|t| serde_json::from_str(&t).ok()).filter(|v: &Value| v.is_object()).unwrap_or_else(|| json!({}))
}

/// булев ключ настроек службы с её умолчанием
pub fn cfg_bool(v: &Value, k: &str) -> bool {
    v[k].as_bool().unwrap_or(!matches!(k, "clipOut" | "openReceived"))
}

impl App {
    /// модуль стоит: завести службу (вторая копия выйдет сама) и подписку — один раз за жизнь шелла
    pub fn phone_start(&mut self) {
        static ON: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
        if !self.st.mods_here.connect || ON.swap(true, std::sync::atomic::Ordering::Relaxed) {
            return;
        }
        if crate::phone::cfg_load()["enabled"].as_bool().unwrap_or(true) {
            App::spawn(&["yami-connect".to_string()]);
        }
        spawn(self.tx.clone());
    }

    /// команда службе в своей нити: ошибка вернётся строкой в Msg::PhoneErr
    pub fn phone_cmd(&self, cmd: Value) {
        let tx = self.tx.clone();
        std::thread::spawn(move || {
            if let Err(e) = call(&cmd) {
                let _ = tx.send(Msg::PhoneErr(e));
            }
        });
    }

    /// команда для показанного устройства
    pub fn phone_do(&mut self, what: &str) {
        let dev = self.st.phone.dev().map(|d| d.id.clone()).unwrap_or_default();
        match what {
            "start" => {
                App::spawn(&["yami-connect".to_string()]);
            }
            "next" => {
                let ids: Vec<String> = self.st.phone.paired().map(|d| d.id.clone()).collect();
                if let Some(i) = ids.iter().position(|i| *i == dev) {
                    self.st.phone.pick = ids[(i + 1) % ids.len()].clone();
                }
                self.dirty_where(|k| matches!(k, crate::app::SKind::Popup | crate::app::SKind::Widget(_)));
            }
            "send" => {
                // выбор файлов — окно yami-files (или zenity) в своей нити, ответ — сразу службе
                let tx = self.tx.clone();
                std::thread::spawn(move || {
                    let files = pick_files();
                    if !files.is_empty() {
                        if let Err(e) = call(&json!({"cmd": "send", "dev": dev, "files": files})) {
                            let _ = tx.send(Msg::PhoneErr(e));
                        }
                    }
                });
            }
            "copyfw" => {
                if let Some(f) = self.st.phone.s.firewall.clone() {
                    std::thread::spawn(move || crate::launcher::wl_copy(f.into_bytes(), "text/plain;charset=utf-8"));
                }
            }
            "announce" => self.phone_cmd(json!({"cmd": "announce"})),
            "ping" => self.phone_cmd(json!({"cmd": "poke", "dev": dev})),
            "link" => {
                // текст из буфера (первая строка): ссылка откроется на телефоне
                let tx = self.tx.clone();
                std::thread::spawn(move || {
                    let out = std::process::Command::new("wl-paste").args(["--no-newline", "--type", "text"]).output();
                    let text: String = out.ok().map(|o| String::from_utf8_lossy(&o.stdout).lines().next().unwrap_or("").trim().chars().take(4000).collect()).unwrap_or_default();
                    let r = if text.is_empty() { Err(crate::i18n::tr("в буфере нет текста").to_string()) } else { call(&json!({"cmd": "text", "dev": dev, "text": text})) };
                    if let Err(e) = r {
                        let _ = tx.send(Msg::PhoneErr(e));
                    }
                });
            }
            "settings" => self.open_settings_tab("phone"),
            c @ ("ring" | "clip" | "browse" | "accept" | "reject" | "unpair" | "notes-clear" | "mute" | "unmount") => self.phone_cmd(json!({"cmd": c, "dev": dev})),
            m @ ("previous" | "play-pause" | "next-track" | "player") => {
                let action = if m == "next-track" { "next" } else { m };
                self.phone_cmd(json!({"cmd": "media", "dev": dev, "action": action}));
            }
            _ => {}
        }
    }

    /// своя кнопка: её команда, в окружении — какое устройство показано
    pub fn phone_run(&mut self, i: usize) {
        let Some(b) = self.st.set.phone_custom.get(i) else { return };
        let (id, name) = self.st.phone.dev().map(|d| (d.id.clone(), d.name.clone())).unwrap_or_default();
        let _ = std::process::Command::new("setsid")
            .args(["-f", "sh", "-c", &b.cmd])
            .env("YAMI_PHONE", id)
            .env("YAMI_PHONE_NAME", name)
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status();
    }

    pub fn phone_msg(&mut self, s: Option<Box<PState>>) {
        let p = &mut self.st.phone;
        match s {
            Some(s) => {
                // новое сопряжение просит внимания: показать его
                let incoming = s.devices.iter().find(|d| d.pairing == "incoming").map(|d| d.id.clone());
                p.up = true;
                p.s = *s;
                p.at = Some(Instant::now());
                if let Some(i) = incoming {
                    p.pick = i;
                }
            }
            None => {
                p.up = false;
                p.s = PState::default();
            }
        }
        self.dirty_where(|k| matches!(k, crate::app::SKind::Bar | crate::app::SKind::Popup | crate::app::SKind::Widget(_) | crate::app::SKind::Modal));
    }

    pub fn phone_err(&mut self, e: String) {
        self.st.phone.err = e;
        self.st.phone.err_at = Some(Instant::now());
        self.dirty_where(|k| matches!(k, crate::app::SKind::Popup | crate::app::SKind::Modal));
    }
}

/// выбрать файлы для отправки: yami-files (несколько), иначе zenity
fn pick_files() -> Vec<String> {
    let nul_sep = crate::proc::have("yami-files");
    let out = if nul_sep {
        std::process::Command::new("yami-files").args(["--pick", "open", "--multiple", "--null", "--title"]).arg(crate::i18n::tr("отправить на телефон")).output()
    } else if crate::proc::have("zenity") {
        std::process::Command::new("zenity").args(["--file-selection", "--multiple", "--separator=\n"]).output()
    } else {
        return vec![];
    };
    let Ok(o) = out else { return vec![] };
    if !o.status.success() {
        return vec![];
    }
    let text = String::from_utf8_lossy(&o.stdout).to_string();
    let sep = if nul_sep { '\0' } else { '\n' };
    text.split(sep).filter(|s| !s.is_empty()).map(|s| crate::icons::uri_path(s).map(|p| p.display().to_string()).unwrap_or_else(|| s.to_string())).collect()
}

// ── рисование ───────────────────────────────────────────────────────────────

/// цвет заряда: мало — тревога, заряжается — «хорошо», иначе акцент
fn bat_color(ui: &Ui, b: PBat, c: C) -> C {
    if b.charge <= 15 && !b.charging {
        ui.t.warn
    } else if b.charging {
        ui.t.ok
    } else {
        c
    }
}

/// четыре столбика сигнала клетками; strength 0..4
fn signal(ui: &mut Ui, x: i32, y: i32, strength: i64, on: C, off: C) {
    for i in 0..4 {
        let h = 3 + i * 3;
        ui.cv.fill(R::new(x + i * 4, y + 12 - h, 3, h), if (i as i64) < strength { on } else { off });
    }
}

/// телефон клетками: корпус с вырезом и кнопкой, экран — уровень заряда
fn art(ui: &mut Ui, r: R, bat: Option<PBat>, online: bool, c: C) {
    let t = ui.t;
    let body = if online { t.text_dim } else { t.border };
    let cell = (r.w / 10).max(2);
    let w = cell * 10;
    let h = (r.h / cell).max(16) * cell;
    let x = r.x + (r.w - w) / 2;
    let y = r.y + (r.h - h) / 2;
    // корпус: рамка в клетку со срезанными углами
    ui.cv.fill(R::new(x + cell, y, w - 2 * cell, cell), body);
    ui.cv.fill(R::new(x + cell, y + h - cell, w - 2 * cell, cell), body);
    ui.cv.fill(R::new(x, y + cell, cell, h - 2 * cell), body);
    ui.cv.fill(R::new(x + w - cell, y + cell, cell, h - 2 * cell), body);
    // динамик и кнопка
    ui.cv.fill(R::new(x + 4 * cell, y + cell, 2 * cell, cell), body);
    ui.cv.fill(R::new(x + 4 * cell, y + h - 2 * cell, 2 * cell, cell), body);
    // экран
    let scr = R::new(x + 2 * cell, y + 3 * cell, w - 4 * cell, h - 6 * cell);
    ui.cv.fill(scr, t.surface_hi.lerp(t.bg, 0.4));
    if let Some(b) = bat.filter(|_| online) {
        let rows = scr.h / cell;
        let lit = ((b.charge.clamp(0, 100) as f32 / 100.0) * rows as f32).ceil() as i32;
        let col = bat_color(ui, b, c);
        for k in 0..lit.min(rows) {
            ui.cv.fill(R::new(scr.x, scr.bottom() - (k + 1) * cell, scr.w, cell - if k + 1 < lit { 1 } else { 0 }), col.fade(0.35 + 0.65 * (k + 1) as f32 / rows.max(1) as f32));
        }
        if b.charging {
            ui.cv.icon("bolt", scr.x + (scr.w - 14) / 2, scr.y + (scr.h - 14) / 2, 2, t.text_hi);
        }
    } else if !online {
        ui.cv.icon("close", scr.x + (scr.w - 14) / 2, scr.y + (scr.h - 14) / 2, 2, t.text_faint);
    }
}

/// модуль бара: значок и заряд; ширина (0 — модуля нет)
pub fn bar(ui: &mut Ui, st: &State, x: i32, h: i32, measure: bool) -> i32 {
    let t = ui.t;
    let p = &st.phone;
    if !st.mods_here.connect {
        return 0;
    }
    let d = p.dev();
    let pct = d.filter(|d| d.online).and_then(|d| d.battery).map(|b| format!("{}%", b.charge)).unwrap_or_default();
    let w = 14 + if pct.is_empty() { 0 } else { 6 + ui.w(PX, &pct) };
    if measure {
        return w;
    }
    let r = R::new(x - 2, 0, w + 4, h - 1);
    let hov = ui.hover(r);
    let asking = p.s.devices.iter().any(|d| d.pairing == "incoming");
    let c = if hov {
        t.text_hi
    } else if asking {
        t.ember
    } else if d.is_some_and(|d| d.online) {
        d.and_then(|d| d.battery).map(|b| bat_color(ui, b, t.text)).unwrap_or(t.text)
    } else {
        t.text_faint
    };
    let cy = h / 2;
    ui.cv.icon(if asking { "link" } else { "phone" }, x, cy - 7, 2, c);
    if d.is_some_and(|d| d.online && !d.notes.is_empty()) {
        ui.cv.fill(R::new(x + 12, cy - 9, 4, 4), t.red);
    }
    if !pct.is_empty() {
        ui.cv.text_in(ui.f, PX, R::new(x + 20, 0, w - 18, h - 1), &pct, c);
    }
    ui.zone(r, Act::Popup("phone"), Cur::Pointer);
    w
}

/// для узкого (бокового) бара: значок над процентами
pub fn bar_narrow(st: &State) -> Option<(&'static str, String, bool)> {
    if !st.mods_here.connect {
        return None;
    }
    let d = st.phone.dev();
    let asking = st.phone.s.devices.iter().any(|d| d.pairing == "incoming");
    let pct = d.filter(|d| d.online).and_then(|d| d.battery).map(|b| format!("{}", b.charge)).unwrap_or_default();
    Some((if asking { "link" } else { "phone" }, pct, d.is_some_and(|d| d.online) || asking))
}

/// части всплывашки по порядку и их высоты: одна раскладка для size и draw
#[derive(Clone, Copy)]
enum Sec {
    Down,
    Pairing,
    Guide,
    Nearby,
    Card,
    Offline,
    Firewall,
    Call,
    Actions,
    Media,
    Xfers,
    Notes,
    Error,
    Foot,
}

const NOTES_SHOWN: usize = 4;

fn nearby(st: &State) -> Vec<&PDev> {
    st.phone.s.devices.iter().filter(|d| !d.paired && d.online).take(4).collect()
}

fn sections(st: &State) -> Vec<(Sec, i32)> {
    let p = &st.phone;
    let mut v = vec![];
    if p.err_at.is_some_and(|t| t.elapsed() < Duration::from_secs(8)) && !p.err.is_empty() {
        v.push((Sec::Error, 26));
    }
    if !p.up {
        v.push((Sec::Down, 64));
        return v;
    }
    let d = p.dev();
    if d.is_some_and(|d| !d.pairing.is_empty()) {
        v.push((Sec::Pairing, 132));
    } else if p.paired().next().is_none() {
        v.push((Sec::Guide, 74));
        let n = nearby(st).len() as i32;
        v.push((Sec::Nearby, 26 + if n == 0 { 26 } else { n * 34 } + 34));
    }
    if let Some(d) = d.filter(|d| d.paired) {
        v.push((Sec::Card, 92));
        if !d.online {
            v.push((Sec::Offline, 46));
        } else {
            if d.call.is_some() {
                v.push((Sec::Call, 36));
            }
            let n = st.set.phone_buttons.len().min(MAX_POPUP) as i32;
            if n > 0 {
                v.push((Sec::Actions, (n + 1) / 2 * 34 + 8));
            }
            if d.media.as_ref().is_some_and(|m| !m.title.is_empty()) {
                v.push((Sec::Media, 62));
            }
        }
    }
    let xf = p.s.transfers.len().min(4);
    if xf > 0 {
        v.push((Sec::Xfers, 26 + xf as i32 * 30));
    }
    if let Some(d) = d.filter(|d| d.paired && d.online && !d.notes.is_empty()) {
        v.push((Sec::Notes, 30 + d.notes.len().min(NOTES_SHOWN) as i32 * 48));
    }
    if p.s.firewall.is_some() && d.is_none_or(|d| !d.online) {
        v.push((Sec::Firewall, 124));
    }
    v.push((Sec::Foot, 36));
    v
}

/// шапка (36), поля тела сверху и снизу (12 + 12), рамка с тенью (6) и части по порядку
pub fn popup_size(st: &State) -> (i32, i32) {
    (420, 66 + sections(st).iter().map(|s| s.1).sum::<i32>())
}

pub fn popup(ui: &mut Ui, st: &State, b: R) {
    let p = &st.phone;
    let d = p.dev();
    let sub = d.filter(|d| d.paired).map(|d| d.name.clone()).unwrap_or_default();
    let mut y = crate::popups::head(ui, b, "phone", "телефон", "");
    // имя устройства — как прислали (не переводится); несколько — стрелка «следующее»
    let t = ui.t;
    let many = p.paired().count() > 1;
    if !sub.is_empty() {
        let tw = ui.w(PX, "телефон");
        ui.cv.text_in(ui.f, PX, R::new(b.x + 30 + tw, b.y, b.w - 70 - tw, 20), &sub, t.text_faint);
    }
    if many {
        ui.ghost(R::new(b.right() - 24, b.y - 2, 24, 22), "right", Act::Phone("next"));
    }
    for (s, h) in sections(st) {
        let r = R::new(b.x, y, b.w, h);
        match s {
            Sec::Error => {
                ui.cv.text_in(ui.f, PX, R::new(r.x, r.y, r.w, 20), &p.err, t.warn);
            }
            Sec::Down => {
                ui.text_in(PX, R::new(r.x, r.y, r.w, 20), "служба yami-connect не запущена", t.text_faint);
                ui.button(R::new(r.x, r.y + 26, 200, 28), "запустить", "play", Tone::Plain, false, true, Act::Phone("start"));
            }
            Sec::Pairing => pairing(ui, d, r),
            Sec::Guide => {
                ui.wrap(PX, R::new(r.x, r.y, r.w, 44), "поставь на телефон приложение KDE Connect (F-Droid или Google Play); телефон и компьютер — в одной сети", t.text_dim, 3);
            }
            Sec::Nearby => {
                ui.text_in(PX, R::new(r.x, r.y, r.w, 20), "рядом", t.text_faint);
                let mut yy = r.y + 26;
                let list = nearby(st);
                if list.is_empty() {
                    ui.text_in(PX, R::new(r.x, yy, r.w, 20), "никого не видно: открой KDE Connect на телефоне", t.text_faint);
                    yy += 26;
                }
                for n in list {
                    let rr = R::new(r.x, yy, r.w, 30);
                    ui.cv.fill(rr, t.surface);
                    ui.cv.icon(if n.kind == "phone" || n.kind == "tablet" { "phone" } else { "screen" }, rr.x + 8, rr.cy() - 7, 2, t.text_dim);
                    ui.cv.text_in(ui.f, PX, R::new(rr.x + 30, rr.y, rr.w - 160, rr.h), &n.name, t.text);
                    ui.button(R::new(rr.right() - 120, rr.y + 3, 116, rr.h - 6), "сопрячь", "link", Tone::Plain, false, true, Act::PhonePair(n.id.clone()));
                    yy += 34;
                }
                ui.button(R::new(r.x, yy, 200, 28), "искать снова", "search", Tone::Plain, false, true, Act::Phone("announce"));
            }
            Sec::Card => {
                if let Some(d) = d {
                    card(ui, d, r, t.red);
                }
            }
            Sec::Offline => {
                ui.wrap(PX, R::new(r.x, r.y, r.w, 40), "не на связи: открой KDE Connect на телефоне, он в той же сети?", t.text_faint, 2);
            }
            Sec::Firewall => firewall(ui, st, r),
            Sec::Call => {
                if let Some(c) = d.and_then(|d| d.call.as_ref()) {
                    ui.cv.fill(R::new(r.x, r.y, r.w, 30), t.red.fade(0.18));
                    ui.cv.icon("bell", r.x + 8, r.y + 8, 2, t.ember);
                    let what = if c.event == "ringing" { crate::tf!("звонит {}", "{} is calling", "{} está ligando", c.who) } else { crate::tf!("разговор: {}", "on a call: {}", "em chamada: {}", c.who) };
                    ui.cv.text_in(ui.f, PX, R::new(r.x + 30, r.y, r.w - 160, 30), &what, t.text_hi);
                    if c.event == "ringing" {
                        ui.button(R::new(r.right() - 124, r.y + 3, 120, 24), "без звука", "mute", Tone::Ghost, false, true, Act::Phone("mute"));
                    }
                }
            }
            Sec::Actions => {
                if let Some(d) = d {
                    actions(ui, st, d, r);
                }
            }
            Sec::Media => {
                if let Some(m) = d.and_then(|d| d.media.as_ref()) {
                    media(ui, st, m, r);
                }
            }
            Sec::Xfers => xfers(ui, st, r),
            Sec::Notes => {
                if let Some(d) = d {
                    notes(ui, d, r);
                }
            }
            Sec::Foot => {
                ui.button(R::new(r.x, r.bottom() - 28, r.w, 28), "настройки телефона", "gear", Tone::Plain, false, true, Act::OpenTab("phone"));
            }
        }
        y += h;
    }
}

/// просьба о сопряжении: большой код, его сверяют с экраном телефона
fn pairing(ui: &mut Ui, d: Option<&PDev>, r: R) {
    let t = ui.t;
    let Some(d) = d else { return };
    let incoming = d.pairing == "incoming";
    let line = if incoming { crate::tf!("{} просит сопряжения", "{} wants to pair", "{} quer parear", d.name) } else { crate::tf!("ждём ответа на {}", "waiting for {} to answer", "aguardando a resposta de {}", d.name) };
    ui.cv.text_in(ui.f, PX, R::new(r.x, r.y, r.w, 20), &line, t.text);
    let code = R::new(r.x, r.y + 26, r.w, 40);
    ui.cv.fill(code, t.surface);
    let spaced: String = d.code.chars().flat_map(|c| [c, ' ']).collect();
    let cw = ui.f.width(PX24, spaced.trim());
    ui.cv.text_in(ui.f, PX24, R::new(code.x + (code.w - cw) / 2, code.y + 4, cw + 4, 32), spaced.trim(), t.ember);
    ui.text_in(PX, R::new(r.x, r.y + 72, r.w, 20), "код должен совпасть с экраном телефона", t.text_faint);
    let bw = (r.w - 10) / 2;
    if incoming {
        ui.button(R::new(r.x, r.y + 98, bw, 28), "принять", "check", Tone::Primary, false, true, Act::Phone("accept"));
        ui.button(R::new(r.x + bw + 10, r.y + 98, bw, 28), "отклонить", "close", Tone::Plain, false, true, Act::Phone("reject"));
    } else {
        ui.button(R::new(r.x, r.y + 98, bw, 28), "отменить", "close", Tone::Plain, false, true, Act::Phone("reject"));
    }
}

/// карточка устройства: телефон клетками, имя, связь, заряд, сигнал
fn card(ui: &mut Ui, d: &PDev, r: R, c: C) {
    let t = ui.t;
    ui.cv.fill(R::new(r.x, r.y, r.w, r.h - 8), t.surface);
    art(ui, R::new(r.x + 8, r.y + 6, 40, r.h - 20), d.battery, d.online, c);
    let x = r.x + 60;
    ui.cv.text_in(ui.f, PX24, R::new(x, r.y + 6, r.w - 70, 28), &d.name, if d.online { t.text_hi } else { t.text_dim });
    let status = if d.online { crate::i18n::tr("на связи").to_string() } else { crate::i18n::tr("не на связи").to_string() };
    let sw = ui.text_in(PX, R::new(x, r.y + 36, 160, 20), &status, if d.online { t.ok } else { t.text_faint });
    if let (true, Some(a)) = (d.online, &d.addr) {
        ui.cv.text_in(ui.f, PX, R::new(x + sw + 10, r.y + 36, r.w - sw - 80, 20), a, t.text_faint);
    }
    let mut bx = x;
    if let Some(b) = d.battery.filter(|_| d.online) {
        let col = bat_color(ui, b, c);
        ui.cv.battery(bx, r.y + 62, 2, b.charge as f32 / 100.0, t.text_dim, col, t.surface_hi.lerp(t.border, 0.45));
        let txt = if b.charging { crate::tf!("{}% · заряжается", "{}% · charging", "{}% · carregando", b.charge) } else { format!("{}%", b.charge) };
        bx += 28 + ui.text_in(PX, R::new(bx + 28, r.y + 58, 200, 20), &txt, t.text_dim) + 16;
    }
    if let Some(s) = d.signal.as_ref().filter(|_| d.online) {
        signal(ui, bx, r.y + 62, s.strength, c, t.border);
        ui.cv.text_in(ui.f, PX, R::new(bx + 20, r.y + 58, 80, 20), &s.kind, t.text_dim);
    }
}

/// кнопки из настроек (`phoneButtons`) по две в ряд; нечётная последняя — во всю ширину
fn actions(ui: &mut Ui, st: &State, d: &PDev, r: R) {
    let bw = (r.w - 8) / 2;
    let list: Vec<&String> = st.set.phone_buttons.iter().take(MAX_POPUP).collect();
    let n = list.len() as i32;
    for (i, id) in list.into_iter().enumerate() {
        let Some((label, icon, on, act)) = button(st, d, id) else { continue };
        let i = i as i32;
        let w = if i == n - 1 && n % 2 == 1 { r.w } else { bw };
        let b = R::new(r.x + (i % 2) * (bw + 8), r.y + (i / 2) * 34, w, 28);
        let mounted = id == "browse" && d.mount.is_some();
        ui.button(b, &label, icon, if mounted { Tone::Ghost } else { Tone::Plain }, mounted, on, act);
    }
}

/// что играет на телефоне и кнопки плеера
fn media(ui: &mut Ui, st: &State, m: &PMedia, r: R) {
    let t = ui.t;
    ui.cv.fill(R::new(r.x, r.y, r.w, r.h - 8), t.surface);
    ui.cv.icon("music", r.x + 8, r.y + 8, 2, if m.playing { t.red } else { t.text_dim });
    let title = if m.artist.is_empty() { m.title.clone() } else { format!("{} — {}", m.artist, m.title) };
    ui.cv.text_in(ui.f, PX, R::new(r.x + 30, r.y + 4, r.w - 150, 20), &title, t.text);
    ui.cv.text_in(ui.f, PX, R::new(r.x + 30, r.y + 24, r.w - 150, 20), &m.player, t.text_faint);
    if m.length > 0 {
        let el = if m.playing { st.phone.at.map(|a| a.elapsed().as_millis().min(i64::MAX as u128) as i64).unwrap_or(0) } else { 0 };
        let f = (m.pos.saturating_add(el) as f32 / m.length as f32).clamp(0.0, 1.0);
        let bar = R::new(r.x + 30, r.y + 46, r.w - 150, 3);
        ui.cv.fill(bar, t.border);
        ui.cv.fill(R::new(bar.x, bar.y, (bar.w as f32 * f) as i32, bar.h), t.red);
    }
    let bx = r.right() - 112;
    ui.ghost(R::new(bx, r.y + 12, 34, 28), "prev", Act::Phone("previous"));
    ui.ghost(R::new(bx + 38, r.y + 12, 34, 28), if m.playing { "pause" } else { "play" }, Act::Phone("play-pause"));
    ui.ghost(R::new(bx + 76, r.y + 12, 34, 28), "next", Act::Phone("next-track"));
}

fn human(n: u64) -> String {
    let f = n as f64;
    if f >= 1e9 {
        format!("{:.1} GB", f / 1e9)
    } else if f >= 1e6 {
        format!("{:.1} MB", f / 1e6)
    } else if f >= 1e3 {
        format!("{:.0} KB", f / 1e3)
    } else {
        format!("{n} B")
    }
}

/// передачи: имя, полоса, сколько; идущую можно отменить
fn xfers(ui: &mut Ui, st: &State, r: R) {
    let t = ui.t;
    ui.text_in(PX, R::new(r.x, r.y, r.w, 20), "передачи", t.text_faint);
    let mut y = r.y + 26;
    for x in st.phone.s.transfers.iter().rev().take(4) {
        ui.cv.icon(if x.incoming { "down" } else { "up" }, r.x, y + 4, 2, t.text_dim);
        let right = match x.state.as_str() {
            "done" => crate::i18n::tr("готово").to_string(),
            "failed" => crate::i18n::tr("не вышло").to_string(),
            _ if x.total > 0 => format!("{}%", ((x.done as u128).saturating_mul(100) / x.total.max(1) as u128).min(100)),
            _ => human(x.done),
        };
        let rw = ui.w(PX, &right) + 4;
        let cancel = x.state == "run";
        let nw = r.w - 22 - rw - if cancel { 30 } else { 8 };
        ui.cv.text_in(ui.f, PX, R::new(r.x + 20, y, nw, 18), &x.name, t.text);
        let bar = R::new(r.x + 20, y + 20, nw, 3);
        ui.cv.fill(bar, t.border);
        let f = if x.state == "done" { 1.0 } else if x.total > 0 { x.done as f32 / x.total as f32 } else { 0.0 };
        ui.cv.fill(R::new(bar.x, bar.y, (bar.w as f32 * f.clamp(0.0, 1.0)) as i32, 3), if x.state == "failed" { t.warn } else { t.red });
        ui.text_right(PX, R::new(r.x, y, r.w - if cancel { 30 } else { 0 }, 18), &right, if x.state == "failed" { t.warn } else { t.text_dim });
        if cancel {
            ui.ghost(R::new(r.right() - 24, y - 2, 24, 22), "close", Act::PhoneCancel(x.id));
        }
        y += 30;
    }
}

/// уведомления телефона: свежие сверху; ответить, смахнуть
fn notes(ui: &mut Ui, d: &PDev, r: R) {
    let t = ui.t;
    ui.text_in(PX, R::new(r.x, r.y, r.w - 170, 20), "уведомления телефона", t.text_faint);
    if d.notes.iter().any(|n| n.clearable) {
        ui.button(R::new(r.right() - 160, r.y - 2, 160, 22), "смахнуть все", "", Tone::Ghost, false, true, Act::Phone("notes-clear"));
    }
    let mut y = r.y + 30;
    for n in d.notes.iter().take(NOTES_SHOWN) {
        let rr = R::new(r.x, y, r.w, 44);
        ui.cv.fill(rr, t.surface);
        let btns = (n.reply as i32 + n.clearable as i32) * 28;
        let head = if n.title.is_empty() { n.app.clone() } else { format!("{} · {}", n.app, n.title) };
        ui.cv.text_in(ui.f, PX, R::new(rr.x + 8, rr.y + 2, rr.w - 16 - btns, 20), &head, t.text_hi);
        let line: String = n.text.lines().next().unwrap_or("").chars().take(120).collect();
        ui.cv.text_in(ui.f, PX, R::new(rr.x + 8, rr.y + 22, rr.w - 16 - btns, 20), &line, t.text_dim);
        let mut bx = rr.right() - 28;
        if n.clearable {
            ui.ghost(R::new(bx, rr.y + 10, 24, 22), "close", Act::PhoneNote(n.key.clone(), "dismiss"));
            bx -= 28;
        }
        if n.reply {
            ui.ghost(R::new(bx, rr.y + 10, 24, 22), "send", Act::PhoneNote(n.key.clone(), "reply"));
        }
        y += 48;
    }
}

/// файрвол закрыл порты: команда, чтобы открыть, и кнопка «скопировать»
fn firewall(ui: &mut Ui, st: &State, r: R) {
    let t = ui.t;
    let Some(cmd) = &st.phone.s.firewall else { return };
    ui.wrap(PX, R::new(r.x, r.y, r.w, 40), "файрвол закрывает порты 1714–1764: телефон не достучится", t.warn, 2);
    ui.cv.fill(R::new(r.x, r.y + 44, r.w, 44), t.code_bg);
    ui.wrap(PX, R::new(r.x + 6, r.y + 46, r.w - 12, 40), cmd, t.text, 2);
    ui.button(R::new(r.x, r.y + 92, 220, 24), "скопировать команду", "copy", Tone::Ghost, false, true, Act::Phone("copyfw"));
}

/// виджет «телефон»: телефон клетками, имя, заряд; побольше — кнопки и музыка
pub fn widget(ui: &mut Ui, st: &State, size: &str, r: R, c: C) {
    let t = ui.t;
    let p = &st.phone;
    let Some(d) = p.dev().filter(|d| d.paired) else {
        ui.zone(r, Act::OpenTab("phone"), Cur::Pointer);
        ui.cv.icon("phone", r.x, r.y + 2, 2, t.text_faint);
        let msg = if !st.mods_here.connect { "телефон: модуль yami-connect не установлен" } else if !p.up { "телефон: служба не запущена" } else { "телефон не сопряжён: щёлкни, чтобы сопрячь" };
        ui.wrap(PX, R::new(r.x + 22, r.y, r.w - 22, r.h), msg, t.text_faint, 3);
        return;
    };
    let big = size != "s";
    let aw = if big { 44 } else { 28 };
    art(ui, R::new(r.x, r.y, aw, if big { r.h.min(110) } else { r.h }), d.battery, d.online, c);
    let x = r.x + aw + 12;
    let w = r.w - aw - 12;
    ui.zone(R::new(r.x, r.y, aw + w, 44), Act::Popup("phone"), Cur::Pointer);
    ui.cv.text_in(ui.f, PX, R::new(x, r.y, w, 20), &d.name, if d.online { t.text_hi } else { t.text_dim });
    let line = match d.battery.filter(|_| d.online) {
        Some(b) if b.charging => crate::tf!("{}% · заряжается", "{}% · charging", "{}% · carregando", b.charge),
        Some(b) => format!("{}%", b.charge),
        None if d.online => crate::i18n::tr("на связи").to_string(),
        None => crate::i18n::tr("не на связи").to_string(),
    };
    let col = d.battery.filter(|_| d.online).map(|b| bat_color(ui, b, c)).unwrap_or(t.text_faint);
    let lw = ui.text_in(PX, R::new(x, r.y + 20, w, 20), &line, col);
    if let Some(s) = d.signal.as_ref().filter(|_| d.online) {
        signal(ui, x + lw + 12, r.y + 24, s.strength, c, t.border);
    }
    if !big || !d.online {
        return;
    }
    let by = r.y + 50;
    let btns: Vec<_> = st.set.phone_widget.iter().filter_map(|id| button(st, d, id)).take(if size == "l" { 4 } else { 3 }).collect();
    let n = (btns.len() as i32).max(3);
    let bw = ((w - (n - 1) * 6) / n).max(28);
    for (i, (_, icon, on, act)) in btns.into_iter().enumerate() {
        ui.button(R::new(x + i as i32 * (bw + 6), by, bw, 28), "", icon, Tone::Ghost, false, on, act);
    }
    if size == "l" {
        let y = by + 40;
        if let Some(m) = d.media.as_ref().filter(|m| !m.title.is_empty()) {
            ui.cv.icon("music", x, y + 3, 2, if m.playing { c } else { t.text_dim });
            let title = if m.artist.is_empty() { m.title.clone() } else { format!("{} — {}", m.artist, m.title) };
            ui.cv.text_in(ui.f, PX, R::new(x + 20, y, w - 20, 20), &title, t.text_dim);
        } else if !d.notes.is_empty() {
            ui.cv.icon("bell", x, y + 3, 2, t.text_dim);
            ui.text_in(PX, R::new(x + 20, y, w - 20, 20), &crate::tf!("уведомлений: {}", "{} notifications", "{} notificações", d.notes.len()), t.text_dim);
        }
    }
}

/// образцы для `shot`: телефон на связи; pair — просит сопряжения; new — рядом несопряжённый и файрвол;
/// none — служба работает, а устройств нет; off — не на связи; buttons — свои кнопки на местах
pub fn mock(st: &mut State, variant: &str) {
    st.mods_here.connect = true;
    if variant == "buttons" {
        let b = |name: &str, icon: &str, cmd: &str| PhoneBtn { name: name.into(), icon: icon.into(), cmd: cmd.into() };
        st.set.phone_custom = vec![b("lights", "bolt", "hass-cli state toggle light.room"), b("mirror", "screen", "scrcpy")];
        st.set.phone_buttons = ["send", "ring", "c:0", "c:1", "play-pause", "link"].map(String::from).to_vec();
        st.set.phone_widget = ["c:0", "ring", "play-pause", "c:1"].map(String::from).to_vec();
    }
    let p = &mut st.phone;
    p.up = variant != "down";
    p.at = Some(Instant::now());
    p.cfg = json!({});
    let mut d = PDev {
        id: "8b1e0c4a9f2d4e6b8a1c3d5e7f9a0b2c".into(),
        name: "Pixel 8".into(),
        kind: "phone".into(),
        paired: true,
        online: true,
        addr: Some("192.168.1.23".into()),
        battery: Some(PBat { charge: 76, charging: false }),
        signal: Some(PSig { kind: "LTE".into(), strength: 3 }),
        media: Some(PMedia { player: "Spotify".into(), title: "Nightcall".into(), artist: "Kavinsky".into(), playing: true, pos: 61_000, length: 258_000, players: 1, ..Default::default() }),
        notes: vec![
            PNote { key: "1".into(), app: "Telegram".into(), title: "Ann".into(), text: "are we still on for tonight?".into(), reply: true, clearable: true, ..Default::default() },
            PNote { key: "2".into(), app: "Gmail".into(), title: "New sign-in".into(), text: "Your account was used on a new device".into(), clearable: true, ..Default::default() },
        ],
        can: PCan { ring: true, browse: true, share: true, clip: true, media: true },
        ..Default::default()
    };
    p.s = PState { id: "a8d3db14d61a94c83d0e811557ef235e".into(), name: "asus".into(), port: 1716, ..Default::default() };
    match variant {
        "pair" => {
            d.paired = false;
            d.pairing = "incoming".into();
            d.code = "6DA2709E".into();
            d.notes.clear();
            d.media = None;
        }
        "new" => {
            d.paired = false;
            d.name = "Galaxy S24".into();
            d.notes.clear();
            d.media = None;
            p.s.firewall = Some("sudo ufw allow 1714:1764/udp && sudo ufw allow 1714:1764/tcp".into());
        }
        "off" => {
            d.online = false;
            d.notes.clear();
            d.media = None;
        }
        _ => {
            p.s.transfers = vec![
                PXfer { id: 1, name: "report.pdf".into(), incoming: false, done: 2_400_000, total: 2_400_000, state: "done".into(), ..Default::default() },
                PXfer { id: 2, name: "IMG_20261113_1842.jpg".into(), incoming: true, done: 2_300_000, total: 3_800_000, state: "run".into(), ..Default::default() },
            ];
        }
    }
    p.s.devices = if variant == "none" { vec![] } else { vec![d] };
    p.pick = String::new();
}
