// Яркость внешних мониторов по DDC/CI (#38): командой ddcutil (её пакет кладёт и правило udev, по
// которому /dev/i2c-* открывает пользователь за экраном). Своей нити нет: работа копится в очереди,
// нить заводится на неё и уходит, когда очередь пуста. Ищем мониторы один раз, когда яркость кому-то
// нужна (модуль бара, панель управления, всплывашка, клавиша), и снова при смене набора экранов;
// тянут ползунок — уходит только последнее значение. Монитор сам по себе (его кнопки) значение не
// сообщает: оно перечитывается, когда открывают всплывашку или панель.

use crate::app::{App, Msg, SKind, State};
use calloop::channel::Sender;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// монитор с DDC/CI: шина i2c, выход («DP-2», как у niri), модель, яркость 0..1
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Mon {
    pub bus: u32,
    pub out: String,
    pub name: String,
    pub val: f32,
}

/// почему мониторов нет (подсказка во всплывашке и в `yami doctor`)
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Why {
    /// ещё не искали
    #[default]
    Unknown,
    Busy,
    NoTool,
    /// нет /dev/i2c-*: не загружен модуль i2c-dev
    NoI2c,
    /// шины есть, но не открываются: нет правила udev или группы i2c
    NoAccess,
    /// никто не ответил: DDC/CI выключен в меню монитора (или его нет)
    Silent,
    Ok,
}

#[derive(Clone, Debug, Default)]
pub struct Ddc {
    pub mons: Vec<Mon>,
    pub why: Why,
    /// экранов было при поиске: стало другое число — искать снова
    pub outs: usize,
    /// последнее поставленное значение — его показывает OSD
    pub shown: f32,
}

#[derive(Default)]
struct Work {
    detect: bool,
    read: bool,
    set: Vec<(u32, f32)>,
}

static WORK: Mutex<Work> = Mutex::new(Work { detect: false, read: false, set: vec![] });
static BUSY: AtomicBool = AtomicBool::new(false);
static TX: Mutex<Option<Sender<Msg>>> = Mutex::new(None);

pub fn init(tx: Sender<Msg>) {
    if let Ok(mut t) = TX.lock() {
        *t = Some(tx);
    }
}

fn send(m: Msg) {
    if let Some(tx) = TX.lock().ok().and_then(|t| t.clone()) {
        let _ = tx.send(m);
    }
}

/// ddcutil с таймаутом: stdout читается параллельно (большой вывод не дедлочит пайп)
fn run(args: &[String], limit: Duration) -> Option<String> {
    use std::io::Read;
    let mut c = Command::new("ddcutil");
    c.args(args).env("LC_ALL", "C").stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null());
    let mut ch = crate::proc::owned(&mut c).spawn().ok()?;
    let mut stdout = ch.stdout.take()?;
    let reader = std::thread::spawn(move || {
        let mut out = String::new();
        let _ = stdout.by_ref().take(1 << 20).read_to_string(&mut out);
        out
    });
    let end = Instant::now() + limit;
    loop {
        match ch.try_wait() {
            Ok(Some(_)) => break,
            Ok(None) if Instant::now() < end => std::thread::sleep(Duration::from_millis(20)),
            _ => {
                let _ = ch.kill();
                let _ = ch.wait();
                return None;
            }
        }
    }
    reader.join().ok()
}

/// `ddcutil detect`: разделы «Display N» (у «Invalid display» DDC не отвечает). Шина из «I2C bus»,
/// выход из «DRM connector» (у ddcutil 2 — «DRM_connector») без «cardN-», модель из «Monitor:»
/// (мфг:модель:серийный, вывод --brief) или «Model:» (полный вывод)
pub fn parse_detect(t: &str) -> Vec<Mon> {
    let mut v: Vec<(Mon, bool)> = vec![];
    let mut cur: Option<(Mon, bool)> = None;
    for l in t.lines() {
        if !l.starts_with(' ') && !l.starts_with('\t') {
            if let Some(m) = cur.take() {
                v.push(m);
            }
            if l.trim_start().starts_with("Display ") {
                cur = Some((Mon::default(), false));
            }
            continue;
        }
        let Some((m, has_bus)) = cur.as_mut() else { continue };
        let Some((k, val)) = l.trim().split_once(':') else { continue };
        let val = val.trim();
        match k.trim() {
            "I2C bus" => {
                if let Some(b) = val.rsplit('-').next().and_then(|n| n.parse().ok()) {
                    m.bus = b;
                    *has_bus = true;
                }
            }
            "DRM connector" | "DRM_connector" => m.out = val.split_once('-').map(|(_, o)| o).unwrap_or(val).to_string(),
            "Monitor" if m.name.is_empty() => m.name = val.split(':').nth(1).unwrap_or("").trim().to_string(),
            "Model" if m.name.is_empty() => m.name = val.to_string(),
            _ => {}
        }
    }
    if let Some(m) = cur {
        v.push(m);
    }
    // принимаем и /dev/i2c-0 (bus == 0 валиден, отсекаем только записи без строки I2C bus)
    let mut v: Vec<Mon> = v.into_iter().filter(|(_, has_bus)| *has_bus).map(|(m, _)| m).collect();
    // имя — только печатное и короткое: оно рисуется в панели
    for m in &mut v {
        m.name = m.name.chars().filter(|c| !c.is_control()).take(40).collect();
        m.out = m.out.chars().filter(|c| c.is_ascii_alphanumeric() || *c == '-').take(24).collect();
        if m.name.is_empty() {
            m.name = if m.out.is_empty() { format!("i2c-{}", m.bus) } else { m.out.clone() };
        }
    }
    v
}

/// `ddcutil getvcp 10 --brief`: «VCP 10 C 50 100» → (0.5, 100)
fn parse_vcp_max(t: &str) -> Option<(f32, u32)> {
    let w: Vec<&str> = t.lines().find(|l| l.starts_with("VCP 10 "))?.split_whitespace().collect();
    let (cur, max) = (w.get(3)?.parse::<f32>().ok()?, w.get(4)?.parse::<u32>().ok()?);
    (max > 0).then(|| ((cur / max as f32).clamp(0.0, 1.0), max))
}

/// `ddcutil getvcp 10 --brief`: «VCP 10 C 50 100» → 0.5
#[cfg(test)]
pub fn parse_vcp(t: &str) -> Option<f32> {
    parse_vcp_max(t).map(|(v, _)| v)
}

fn bus_arg(bus: u32) -> String {
    format!("--bus={bus}")
}

fn read_with_max(bus: u32) -> Option<(f32, u32)> {
    parse_vcp_max(&run(&[bus_arg(bus), "--brief".into(), "getvcp".into(), "10".into()], Duration::from_secs(5))?)
}

/// шины i2c и реальный максимум VCP 10 каждого найденного монитора (переживают сон воркера)
static KNOWN: Mutex<Vec<(u32, u32)>> = Mutex::new(Vec::new());

/// шины i2c есть и открываются ли (ddcutil молча не найдёт ничего — скажем почему)
fn i2c() -> Why {
    let buses: Vec<std::path::PathBuf> = std::fs::read_dir("/dev").into_iter().flatten().flatten().map(|e| e.path()).filter(|p| p.file_name().is_some_and(|n| n.to_string_lossy().starts_with("i2c-"))).collect();
    if buses.is_empty() {
        return Why::NoI2c;
    }
    let ok = buses.iter().any(|p| std::fs::OpenOptions::new().read(true).write(true).open(p).is_ok());
    if ok {
        Why::Ok
    } else {
        Why::NoAccess
    }
}

fn detect_now() -> Ddc {
    if !crate::proc::have("ddcutil") {
        return Ddc { why: Why::NoTool, ..Default::default() };
    }
    let why = i2c();
    if why != Why::Ok {
        return Ddc { why, ..Default::default() };
    }
    let mut mons = run(&["--brief".into(), "detect".into()], Duration::from_secs(30)).map(|t| parse_detect(&t)).unwrap_or_default();
    let mut known_next: Vec<(u32, u32)> = vec![];
    // монитор, который не отдал яркость, двигать нечем
    mons.retain_mut(|m| match read_with_max(m.bus) {
        Some((v, max)) => {
            m.val = v;
            known_next.push((m.bus, max));
            true
        }
        None => false,
    });
    if let Ok(mut k) = KNOWN.lock() {
        *k = known_next;
    }
    Ddc { why: if mons.is_empty() { Why::Silent } else { Why::Ok }, mons, ..Default::default() }
}

fn kick() {
    if BUSY.swap(true, Ordering::SeqCst) {
        return;
    }
    let _ = std::thread::Builder::new().name("ddc".into()).spawn(|| loop {
        let w = WORK.lock().map(|mut w| std::mem::take(&mut *w)).unwrap_or_default();
        if !w.detect && !w.read && w.set.is_empty() {
            BUSY.store(false, Ordering::SeqCst);
            // пока гасли, пришла новая работа — взять её самим, если никто не взял
            let more = WORK.lock().is_ok_and(|w| w.detect || w.read || !w.set.is_empty());
            if more && !BUSY.swap(true, Ordering::SeqCst) {
                continue;
            }
            return;
        }
        // сначала то, что тянут: ползунок не ждёт перечитывания; масштабируем от реального VCP max монитора
        for (bus, v) in w.set {
            let max = KNOWN.lock().ok().and_then(|k| k.iter().find(|(b, _)| *b == bus).map(|(_, m)| *m)).unwrap_or(100);
            let val = (v.clamp(0.0, 1.0) * max as f32).round() as u32;
            let _ = run(&[bus_arg(bus), "--noverify".into(), "setvcp".into(), "10".into(), val.to_string()], Duration::from_secs(5));
        }
        if w.detect {
            let d = detect_now();
            send(Msg::Ddc(d));
        } else if w.read {
            let buses: Vec<u32> = KNOWN.lock().ok().map(|k| k.iter().map(|(b, _)| *b).collect()).unwrap_or_default();
            for bus in buses {
                if let Some((v, max)) = read_with_max(bus) {
                    if let Ok(mut k) = KNOWN.lock() {
                        if let Some(entry) = k.iter_mut().find(|(b, _)| *b == bus) {
                            entry.1 = max;
                        }
                    }
                    send(Msg::DdcVal(bus, v));
                }
            }
        }
    });
}

fn queue(f: impl FnOnce(&mut Work)) {
    if let Ok(mut w) = WORK.lock() {
        f(&mut w);
    }
    kick();
}

/// найти мониторы (заново)
pub fn detect() {
    queue(|w| w.detect = true);
}

/// перечитать яркость найденных
pub fn refresh() {
    queue(|w| w.read = true);
}

/// поставить яркость монитору: копится, уходит последнее
pub fn set(bus: u32, v: f32) {
    queue(|w| {
        w.set.retain(|(b, _)| *b != bus);
        w.set.push((bus, v));
    });
}

/// яркость для бара, OSD и ползунка панели: подсветка ноутбука, иначе монитор на этом выходе, иначе первый
pub fn level(st: &State, out: &str) -> Option<f32> {
    st.bright.or_else(|| st.ddc.mons.iter().find(|m| m.out == out).or(st.ddc.mons.first()).map(|m| m.val))
}

/// подсказка, когда внешних мониторов не видно
pub fn hint(why: Why) -> &'static str {
    match why {
        Why::NoTool => "внешние мониторы — через ddcutil: поставь пакет ddcutil",
        Why::NoI2c => "ddcutil не видит шин i2c: загрузи модуль i2c-dev",
        Why::NoAccess => "нет доступа к /dev/i2c-*: нужна группа i2c или правило udev ddcutil",
        Why::Silent => "мониторы не ответили: включи DDC/CI в меню монитора",
        Why::Busy => "ищу мониторы…",
        Why::Unknown | Why::Ok => "",
    }
}

impl App {
    /// яркость кому-то нужна: найти мониторы, если ещё не искали или экранов стало другое число,
    /// иначе перечитать (их могли сменить кнопками монитора)
    pub fn ddc_want(&mut self, reread: bool) {
        let outs = self.outputs.outputs().count();
        match self.st.ddc.why {
            Why::Busy => {}
            Why::Unknown => {
                self.st.ddc.why = Why::Busy;
                self.st.ddc.outs = outs;
                detect();
            }
            _ if self.st.ddc.outs != outs => {
                self.st.ddc.outs = outs;
                detect();
            }
            Why::Ok if reread => refresh(),
            _ => {}
        }
    }

    /// модуль `bright` на баре: мониторы ищутся сразу, чтобы он показал число
    pub fn ddc_sync(&mut self) {
        let s = &self.st.set;
        if s.bar_left.iter().chain(&s.bar_center).chain(&s.bar_right).any(|m| m == "bright") {
            self.ddc_want(false);
        }
    }

    /// `msg bright up|down|+N|-N|N`: подсветка ноутбука, иначе мониторы на выходе с фокусом (нет такого —
    /// все). Мониторы ещё не найдены — команда ждёт поиска (pending)
    pub fn bright_cmd(&mut self, arg: &str) {
        let arg = arg.trim().trim_end_matches('%');
        let step = |v: f32| -> f32 {
            match arg {
                "up" => v + 0.05,
                "down" => v - 0.05,
                a if a.starts_with('+') || a.starts_with('-') => v + a.parse::<f32>().unwrap_or(0.0) / 100.0,
                a => a.parse::<f32>().map(|n| n / 100.0).unwrap_or(v),
            }
            .clamp(0.01, 1.0)
        };
        if let Some(v) = self.st.bright {
            let v = step(v);
            self.st.bright = Some(v);
            crate::bright::set(v);
        } else if !self.st.ddc.mons.is_empty() {
            let out = self.focus_out();
            let here = self.st.ddc.mons.iter().any(|m| m.out == out);
            let base = level(&self.st, &out).unwrap_or(0.5);
            let v = step(base);
            self.st.ddc.shown = v;
            for m in self.st.ddc.mons.iter_mut().filter(|m| !here || m.out == out) {
                m.val = v;
                set(m.bus, v);
            }
        } else {
            if matches!(self.st.ddc.why, Why::Unknown | Why::Busy) {
                self.st.ddc_pending = Some(arg.to_string());
                self.ddc_want(false);
            }
            return;
        }
        if self.st.set.osd_bright && !self.st.popup_is("control") && !self.st.popup_is("bright") {
            self.show_osd("bright");
        }
        self.dirty_where(|k| matches!(k, SKind::Bar | SKind::Popup | SKind::Osd));
    }

    /// ползунок монитора во всплывашке
    pub fn ddc_drag(&mut self, i: usize, v: f32) {
        let Some(m) = self.st.ddc.mons.get_mut(i) else { return };
        let v = v.clamp(0.01, 1.0);
        if (m.val - v).abs() < 0.005 {
            return;
        }
        m.val = v;
        set(m.bus, v);
        self.st.ddc.shown = v;
        self.dirty_where(|k| matches!(k, SKind::Bar | SKind::Popup));
    }

    /// все мониторы разом (ползунок панели управления без подсветки)
    pub fn ddc_all(&mut self, v: f32) {
        for i in 0..self.st.ddc.mons.len() {
            self.ddc_drag(i, v);
        }
    }

    /// пришёл результат поиска: отложенная команда клавиши — теперь
    pub fn ddc_found(&mut self, mut d: Ddc) {
        d.outs = self.st.ddc.outs;
        self.st.ddc = d;
        if let Some(a) = self.st.ddc_pending.take() {
            if !self.st.ddc.mons.is_empty() {
                self.bright_cmd(&a);
            }
        }
        self.dirty_where(|k| matches!(k, SKind::Bar | SKind::Popup));
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn detect_output() {
        // ddcutil 2.x, --brief: два монитора, третий не отвечает
        let t = "Display 1\n   I2C bus:          /dev/i2c-4\n   DRM_connector:    card1-DP-2\n   Monitor:          ACR:KG241Y P3:1234\n\nDisplay 2\n   I2C bus:  /dev/i2c-7\n   DRM connector:    card0-HDMI-A-1\n   Monitor:          DEL:DELL U2415:CFV9N\n\nInvalid display\n   I2C bus:  /dev/i2c-9\n   DRM connector:    card0-eDP-1\n   DDC communication failed\n";
        let m = super::parse_detect(t);
        assert_eq!(m.len(), 2);
        assert_eq!((m[0].bus, m[0].out.as_str(), m[0].name.as_str()), (4, "DP-2", "KG241Y P3"));
        assert_eq!((m[1].bus, m[1].out.as_str(), m[1].name.as_str()), (7, "HDMI-A-1", "DELL U2415"));
        // полный вывод ddcutil 1.x: модель в EDID synopsis
        let full = "Display 1\n   I2C bus:             /dev/i2c-3\n   DRM connector:       card0-DP-1\n   EDID synopsis:\n      Mfg id:           GSM\n      Model:            LG ULTRAGEAR\n   VCP version:         2.1\n";
        let m = super::parse_detect(full);
        assert_eq!((m[0].bus, m[0].out.as_str(), m[0].name.as_str()), (3, "DP-1", "LG ULTRAGEAR"));
        assert!(super::parse_detect("No displays found.\n").is_empty());
    }

    #[test]
    fn vcp_output() {
        assert_eq!(super::parse_vcp("VCP 10 C 50 100\n"), Some(0.5));
        assert_eq!(super::parse_vcp("VCP 10 C 80 80\n"), Some(1.0));
        assert_eq!(super::parse_vcp("VCP 10 ERR\n"), None);
        assert_eq!(super::parse_vcp("VCP 10 C 5 0\n"), None);
    }
}
