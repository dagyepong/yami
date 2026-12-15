// Hyprland по его сокетам ($XDG_RUNTIME_DIR/hypr/$HYPRLAND_INSTANCE_SIGNATURE): .socket2.sock — поток
// событий, .socket.sock — запросы (j/clients, dispatch …). Шелл думает словами niri: нить событий после
// каждой пачки строк спрашивает окна, столы и мониторы и шлёт их так, как прислал бы niri
// (WorkspacesChanged, WindowsChanged, WindowOpenedOrChanged…), а действия niri (FocusWindow…) здесь
// переводятся в диспетчеры. Диспетчеры у Hyprland двух видов: с 0.55 конфиг на Lua и `dispatch` берёт
// выражение `hl.dsp.…`, раньше — `dispatch имя аргументы`; какой вид у запущенного, узнаётся пробой.
//
// Свёрнутое окно уезжает на спрятанный стол special:yami; окна там — «свёрнутые» и после перезапуска шелла.

use serde_json::{json, Value};
use std::collections::HashSet;
use std::io::{BufRead, BufReader, Read, Write};
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::sync::OnceLock;
use std::time::Duration;

/// куда уезжают свёрнутые окна
pub const MIN_WS: &str = "special:yami";

pub fn dir() -> Option<PathBuf> {
    let sig = std::env::var("HYPRLAND_INSTANCE_SIGNATURE").ok().filter(|s| !s.is_empty() && !s.contains('/'))?;
    let run = std::env::var_os("XDG_RUNTIME_DIR").map(PathBuf::from).map(|r| r.join("hypr").join(&sig));
    // до 0.40 сокеты лежали в /tmp/hypr: папку там может завести любой, она должна быть нашей
    let ours = |p: &PathBuf| {
        use std::os::unix::fs::MetadataExt;
        std::fs::symlink_metadata(p).is_ok_and(|m| m.is_dir() && m.uid() == yami_px::trash::uid())
    };
    run.filter(|p| p.is_dir()).or_else(|| Some(PathBuf::from("/tmp/hypr").join(&sig)).filter(ours))
}

/// запрос по .socket.sock: Hyprland отвечает и закрывает. Сокет открыт ровно на запрос — Hyprland
/// обслуживает их по одному и ждёт медленного клиента
pub fn request(cmd: &str) -> Option<String> {
    let mut s = UnixStream::connect(dir()?.join(".socket.sock")).ok()?;
    let _ = s.set_read_timeout(Some(Duration::from_secs(2)));
    let _ = s.set_write_timeout(Some(Duration::from_secs(2)));
    s.write_all(cmd.as_bytes()).ok()?;
    // читаем байтами с потолком 16 МБ: не-UTF-8 заголовки XWayland/Wine не рвут запрос
    let mut out = Vec::new();
    s.take(16 << 20).read_to_end(&mut out).ok()?;
    Some(String::from_utf8_lossy(&out).into_owned())
}

pub fn json(what: &str) -> Option<Value> {
    serde_json::from_str(&request(&format!("j/{what}"))?).ok()
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Dialect {
    /// Hyprland ≥ 0.55: hyprland.lua, `dispatch hl.dsp.…`
    Lua,
    /// старый: hyprland.conf, `dispatch focuswindow address:0x…`
    Legacy,
}

/// вид диспетчеров запущенного Hyprland: пустое Lua-действие либо проходит, либо «нет такого»
pub fn dialect() -> Dialect {
    static D: OnceLock<Dialect> = OnceLock::new();
    *D.get_or_init(|| match request("dispatch hl.dsp.no_op()") {
        Some(r) if r.trim() == "ok" => Dialect::Lua,
        Some(_) => Dialect::Legacy,
        None => crate::hyprcfg::file_dialect(),
    })
}

/// версия запущенного Hyprland («0.57.2»): спрашивается раз за процесс (её рисует шаг первой настройки)
pub fn version() -> String {
    static V: OnceLock<String> = OnceLock::new();
    V.get_or_init(|| json("version").and_then(|v| v["tag"].as_str().map(|t| t.trim_start_matches('v').to_string())).unwrap_or_default()).clone()
}

/// строка для Lua в двойных кавычках
pub fn lua_str(s: &str) -> String {
    let mut o = String::with_capacity(s.len() + 2);
    o.push('"');
    for c in s.chars() {
        match c {
            '\\' => o.push_str("\\\\"),
            '"' => o.push_str("\\\""),
            '\n' => o.push_str("\\n"),
            c if c.is_control() => {}
            c => o.push(c),
        }
    }
    o.push('"');
    o
}

/// команда оболочки руками Hyprland (не ребёнок шелла)
pub fn exec(cmd: &str) -> bool {
    let d = match dialect() {
        Dialect::Lua => format!("dispatch hl.dsp.exec_cmd({})", lua_str(cmd)),
        Dialect::Legacy => format!("dispatch exec {}", cmd.replace(['\n', '\r'], "; ")),
    };
    request(&d).is_some_and(|r| r.trim() == "ok")
}

// ── поток событий ────────────────────────────────────────────────────────────

/// что показать после пачки событий
#[derive(Default)]
struct Due {
    state: bool,
    kb: bool,
    /// показ экрана начался (true) или кончился: старое событие (screencast) и новое с целью (screencastv2)
    cast1: Vec<bool>,
    cast2: Vec<(bool, String)>,
    /// сменились только заголовки (терминал, браузер, плеер — чаще всего): без запросов, по прошлому списку
    titles: Vec<(u64, String)>,
    /// программа просит свернуть (1) или вернуть (0) окно: кнопка «свернуть» в её заголовке, чужая панель задач.
    /// Сам Hyprland сворачивать не умеет — это делает шелл
    min: Vec<(u64, bool)>,
}

fn classify(line: &str, due: &mut Due, urgent: &mut HashSet<u64>) {
    let (ev, data) = line.split_once(">>").unwrap_or((line, ""));
    match ev {
        "activelayout" => due.kb = true,
        "screencast" => due.cast1.push(data.starts_with('1')),
        // «1,monitor,DP-1» / «0,window,55aa…»
        "screencastv2" => {
            let mut p = data.splitn(3, ',');
            let on = p.next() == Some("1");
            let target = format!("{},{}", p.next().unwrap_or(""), p.next().unwrap_or(""));
            due.cast2.push((on, target));
        }
        "urgent" => {
            if let Some(a) = addr(data) {
                urgent.insert(a);
            }
            due.state = true;
        }
        "activewindowv2" => {
            if let Some(a) = addr(data) {
                urgent.remove(&a);
            }
            due.state = true;
        }
        // уже есть v2 с тем же смыслом: вторая строка того же события — без лишнего запроса
        "activewindow" | "workspace" | "focusedmon" | "createworkspace" | "destroyworkspace" | "moveworkspace" | "monitoradded" | "monitorremoved" | "movewindow" | "windowtitle" | "activespecial" => {}
        "minimized" => {
            if let (Some(a), Some((_, on))) = (addr(data), data.split_once(',')) {
                due.min.retain(|(x, _)| *x != a);
                due.min.push((a, on.trim() == "1"));
            }
            due.state = true;
        }
        "windowtitlev2" => {
            if let (Some(a), Some((_, t))) = (addr(data), data.split_once(',')) {
                due.titles.retain(|(x, _)| *x != a);
                due.titles.push((a, t.to_string()));
            }
        }
        "openwindow" | "closewindow" | "movewindowv2" | "changefloatingmode" | "workspacev2" | "focusedmonv2" | "createworkspacev2" | "destroyworkspacev2" | "moveworkspacev2" | "renameworkspace" | "monitoraddedv2" | "monitorremovedv2" | "activespecialv2" | "fullscreen" | "pin" | "togglegroup" | "moveintogroup" | "moveoutofgroup" | "configreloaded" => due.state = true,
        _ => {}
    }
}

/// адрес окна «0x55d1…» (или без 0x) → число
pub fn addr(s: &str) -> Option<u64> {
    let a = s.split(',').next()?.trim();
    u64::from_str_radix(a.strip_prefix("0x").unwrap_or(a), 16).ok()
}

/// ключ стола: номер; у именованного Hyprland ≥ 0.57 номера нет (только address и name) — ключ из имени,
/// всегда один и тот же и далеко от номеров. Пустое имя (нет спрятанного стола у монитора) — None
fn ws_id(w: &Value) -> Option<i64> {
    if let Some(id) = w["id"].as_i64() {
        return Some(id);
    }
    let name = w["name"].as_str().filter(|s| !s.is_empty()).or(w["address"].as_str().filter(|s| !s.is_empty()))?;
    // FNV-1a: стабильно между запусками (DefaultHasher — нет)
    let h = name.bytes().fold(0xcbf2_9ce4_8422_2325u64, |h, b| (h ^ b as u64).wrapping_mul(0x100_0000_01b3));
    Some((1i64 << 40) + (h & ((1 << 40) - 1)) as i64)
}

pub fn selector(id: u64) -> String {
    format!("address:0x{id:x}")
}

/// нить: поток событий; при обрыве (Hyprland перезапустили) — заново через секунду
pub fn spawn_stream(send: impl Fn(Value) + Send + 'static) {
    let _ = std::thread::Builder::new().name("hypr-events".into()).spawn(move || {
        // вид диспетчеров — здесь, заранее: первое действие на нити Wayland не ждёт пробы
        let _ = dialect();
        let mut urgent: HashSet<u64> = HashSet::new();
        loop {
            if let Some(s) = dir().and_then(|d| UnixStream::connect(d.join(".socket2.sock")).ok()) {
                let mut known: Option<HashSet<u64>> = None;
                let mut last: Vec<Value> = vec![];
                refresh(&send, &mut known, &urgent, &mut last);
                keyboard(&send, false);
                let fd = std::os::fd::AsRawFd::as_raw_fd(&s);
                let mut r = BufReader::new(s);
                let mut raw = Vec::new();
                let mut casts = Casts::default();
                loop {
                    // новый показ экрана ждёт, не кончится ли он сам (снимок экрана); не кончился — виден
                    if let Some(ms) = casts.wait_ms() {
                        if ms <= 0 || (r.buffer().is_empty() && !readable(fd, ms)) {
                            if let Some(list) = casts.settle() {
                                cast(&send, &list);
                            }
                            continue;
                        }
                    }
                    raw.clear();
                    match r.read_until(b'\n', &mut raw) {
                        Ok(0) | Err(_) => break,
                        Ok(_) => {}
                    }
                    let mut due = Due::default();
                    let line = String::from_utf8_lossy(&raw);
                    classify(line.trim_end(), &mut due, &mut urgent);
                    // пачка: что пришло следом за 30 мс — одним запросом, но не дольше 120 мс / 64 строк
                    // (иначе частые события замораживают refresh())
                    let batch_end = std::time::Instant::now() + Duration::from_millis(120);
                    let mut n_ev = 1usize;
                    while n_ev < 64 && std::time::Instant::now() < batch_end && (!r.buffer().is_empty() || readable(fd, 30)) {
                        raw.clear();
                        if !matches!(r.read_until(b'\n', &mut raw), Ok(n) if n > 0) {
                            break;
                        }
                        let l = String::from_utf8_lossy(&raw);
                        classify(l.trim_end(), &mut due, &mut urgent);
                        n_ev += 1;
                    }
                    if due.state {
                        refresh(&send, &mut known, &urgent, &mut last);
                        for (a, on) in due.min {
                            send(json!({"YamiMinimizeRequest": {"id": a, "minimized": on}}));
                        }
                    } else {
                        for (a, t) in due.titles {
                            if let Some(w) = last.iter_mut().find(|w| w["id"].as_u64() == Some(a)) {
                                w["title"] = json!(t);
                                send(json!({"WindowOpenedOrChanged": {"window": w.clone()}}));
                            }
                        }
                    }
                    if due.kb {
                        keyboard(&send, true);
                    }
                    let evs = if due.cast2.is_empty() { due.cast1.into_iter().map(|on| (on, String::new())).collect() } else { due.cast2 };
                    if let Some(list) = casts.note(evs) {
                        cast(&send, &list);
                    }
                }
            }
            std::thread::sleep(Duration::from_secs(1));
        }
    });
}

fn readable(fd: i32, ms: i32) -> bool {
    let mut p = libc::pollfd { fd, events: libc::POLLIN, revents: 0 };
    // SAFETY: один pollfd на стеке
    unsafe { libc::poll(&mut p, 1, ms) > 0 }
}

/// окна, столы и мониторы — как их прислал бы niri; новые окна — отдельными событиями (так шелл
/// узнаёт, что окно открылось). Первый раз — весь список сразу (восстановление сеанса ждёт его)
fn refresh(send: &dyn Fn(Value), known: &mut Option<HashSet<u64>>, urgent: &HashSet<u64>, last: &mut Vec<Value>) {
    let (Some(clients), Some(wss), Some(mons)) = (json("clients"), json("workspaces"), json("monitors")) else { return };
    let active = json("activewindow").and_then(|w| addr(w["address"].as_str()?)).unwrap_or(0);
    let (ws, wins) = model(&clients, &wss, &mons, active, urgent);
    last.clone_from(&wins);
    send(json!({"WorkspacesChanged": {"workspaces": ws}}));
    let ids: HashSet<u64> = wins.iter().filter_map(|w| w["id"].as_u64()).collect();
    match known {
        None => send(json!({"WindowsChanged": {"windows": wins}})),
        Some(k) => {
            let (old, new): (Vec<Value>, Vec<Value>) = wins.into_iter().partition(|w| w["id"].as_u64().is_some_and(|i| k.contains(&i)));
            send(json!({"WindowsChanged": {"windows": old}}));
            for w in new {
                send(json!({"WindowOpenedOrChanged": {"window": w}}));
            }
        }
    }
    *known = Some(ids);
}

/// перевод ответов Hyprland в словарь niri: (столы, окна)
fn model(clients: &Value, wss: &Value, mons: &Value, active: u64, urgent: &HashSet<u64>) -> (Vec<Value>, Vec<Value>) {
    let mons: Vec<&Value> = mons.as_array().map(|a| a.iter().collect()).unwrap_or_default();
    let mon_of = |name: &str| mons.iter().find(|m| m["name"].as_str() == Some(name)).copied();
    let origin = |m: Option<&Value>| m.map(|m| (m["x"].as_f64().unwrap_or(0.0), m["y"].as_f64().unwrap_or(0.0))).unwrap_or((0.0, 0.0));
    let focused_mon = mons.iter().find(|m| m["focused"].as_bool() == Some(true)).and_then(|m| m["name"].as_str()).unwrap_or("");
    let cl: Vec<&Value> = clients.as_array().map(|a| a.iter().collect()).unwrap_or_default();
    let mut ws = vec![];
    let mut named = 0u32;
    for w in wss.as_array().into_iter().flatten() {
        let (Some(id), Some(name)) = (ws_id(w), w["name"].as_str()) else { continue };
        if name.starts_with("special:") || id == 0 {
            continue;
        }
        let out = w["monitor"].as_str().unwrap_or("");
        let numbered = name == id.to_string();
        let idx = if numbered && id > 0 {
            id as u32
        } else {
            named += 1;
            1000 + named
        };
        let is_active = mon_of(out).and_then(|m| ws_id(&m["activeWorkspace"])) == Some(id);
        let urg = cl.iter().any(|c| ws_id(&c["workspace"]) == Some(id) && c["address"].as_str().and_then(addr).is_some_and(|a| urgent.contains(&a)));
        ws.push(json!({
            "id": id as u64, "idx": idx, "name": if numbered { Value::Null } else { json!(name) }, "output": out,
            "is_active": is_active, "is_focused": is_active && out == focused_mon, "is_urgent": urg,
        }));
    }
    let mut wins = vec![];
    for c in cl {
        let Some(id) = c["address"].as_str().and_then(addr) else { continue };
        // в свёрнутой группе (вкладки) видна одна; невидимые и не отрисованные — не окна для бара
        if c["mapped"].as_bool() == Some(false) || c["hidden"].as_bool() == Some(true) {
            continue;
        }
        let wsname = c["workspace"]["name"].as_str().unwrap_or("");
        let wsid = ws_id(&c["workspace"]).unwrap_or(0);
        let special = wsname.starts_with("special:");
        let mon = mons.iter().find(|m| m["id"].as_i64() == c["monitor"].as_i64()).copied();
        let (mx, my) = origin(mon);
        let at = (c["at"][0].as_f64().unwrap_or(0.0) - mx, c["at"][1].as_f64().unwrap_or(0.0) - my);
        let size = (c["size"][0].as_f64().unwrap_or(0.0), c["size"][1].as_f64().unwrap_or(0.0));
        let floating = c["floating"].as_bool().unwrap_or(false);
        let class = c["class"].as_str().filter(|s| !s.is_empty()).or(c["initialClass"].as_str()).unwrap_or("");
        // порядок фокуса: 0 — последний; niri даёт метку времени, больше — позже
        let order = 1_000_000.0 - c["focusHistoryID"].as_f64().unwrap_or(999_999.0);
        let mut layout = json!({"tile_size": [size.0, size.1]});
        if floating {
            layout["tile_pos_in_workspace_view"] = json!([at.0, at.1]);
        } else {
            // порядок слева направо, сверху вниз — как колонки niri
            layout["pos_in_scrolling_layout"] = json!([(at.0.max(0.0) as u32) + 1, ((at.1.max(0.0) / 4.0) as u32) + 1]);
        }
        wins.push(json!({
            "id": id, "title": c["title"].as_str().unwrap_or(""), "app_id": class,
            "workspace_id": if special || wsid == 0 { Value::Null } else { json!(wsid as u64) },
            "is_floating": floating, "is_focused": id == active, "is_urgent": urgent.contains(&id),
            "is_fullscreen": (c["fullscreen"].as_i64().unwrap_or(0) & 2) != 0,
            "pid": c["pid"].as_u64(), "focus_timestamp": {"secs": order, "nanos": 0}, "layout": layout,
            "is_minimized": wsname == MIN_WS,
        }));
    }
    (ws, wins)
}

/// раскладка клавиатуры: главная клавиатура, её раскладки (коды) и текущая
fn keyboard(send: &dyn Fn(Value), switched: bool) {
    let Some(d) = json("devices") else { return };
    let kbs: Vec<&Value> = d["keyboards"].as_array().map(|a| a.iter().collect()).unwrap_or_default();
    let Some(k) = kbs.iter().find(|k| k["main"].as_bool() == Some(true)).or(kbs.last()) else { return };
    let active = k["active_keymap"].as_str().unwrap_or("").to_string();
    let codes: Vec<String> = k["layout"].as_str().unwrap_or("").split(',').map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect();
    // у новых Hyprland есть номер текущей; у старых — только имя текущей, её и покажем
    let (names, idx) = match k["active_layout_index"].as_u64() {
        Some(i) if (i as usize) < codes.len() && codes.len() > 1 => {
            let mut n: Vec<String> = codes.iter().map(|c| layout_name(c)).collect();
            n[i as usize] = active.clone();
            (n, i)
        }
        _ => (vec![active], 0),
    };
    send(json!({"KeyboardLayoutsChanged": {"keyboard_layouts": {"names": names, "current_idx": idx}}}));
    if switched {
        send(json!({"KeyboardLayoutSwitched": {"idx": idx}}));
    }
}

/// имя раскладки по коду xkb — как его пишет xkb (по нему бар берёт две буквы)
fn layout_name(code: &str) -> String {
    let base = code.split('(').next().unwrap_or(code);
    match base {
        "us" => "English (US)",
        "gb" => "English (UK)",
        "ru" => "Russian",
        "ua" => "Ukrainian",
        "by" => "Belarusian",
        "de" => "German",
        "fr" => "French",
        "es" => "Spanish",
        "pt" => "Portuguese",
        "br" => "Portuguese (Brazil)",
        "pl" => "Polish",
        "it" => "Italian",
        _ => return base.to_uppercase(),
    }
    .into()
}

/// показ экрана: Hyprland шлёт начало и конец каждого — и трансляции (портал), и снимка экрана (grim:
/// снимают и шелл, и yami-shot). Чей он, не сказано, поэтому считаем: сколько идёт сейчас и что
/// показывают. Новый показ виден, только если не кончился за SETTLE (снимок длится доли секунды); конец
/// снимка посреди трансляции её не гасит — счётчик не дошёл до нуля
#[derive(Default)]
struct Casts {
    /// цель («monitor,DP-1», «window,55aa», у старого Hyprland пусто) → сколько показов идёт
    live: std::collections::BTreeMap<String, u32>,
    /// что шелл сейчас показывает
    shown: Vec<String>,
    /// с какого мгновения ждём, не кончится ли новый показ
    since: Option<std::time::Instant>,
}

const SETTLE: Duration = Duration::from_millis(600);

impl Casts {
    /// события пачки; Some — новый список для шелла
    fn note(&mut self, evs: Vec<(bool, String)>) -> Option<Vec<String>> {
        if evs.is_empty() {
            return None;
        }
        for (on, t) in evs {
            let n = self.live.entry(t).or_insert(0);
            *n = if on { *n + 1 } else { n.saturating_sub(1) };
        }
        self.live.retain(|_, n| *n > 0);
        let now: Vec<String> = self.live.keys().cloned().collect();
        if now.is_empty() {
            self.since = None;
            if self.shown.is_empty() {
                return None;
            }
            self.shown.clear();
            return Some(vec![]);
        }
        if self.shown.is_empty() {
            self.since.get_or_insert_with(std::time::Instant::now);
            return None;
        }
        (now != self.shown).then(|| {
            self.shown = now.clone();
            now
        })
    }

    /// сколько ещё ждать (мс), пока новый показ не станет видным; None — не ждём
    fn wait_ms(&self) -> Option<i32> {
        self.since.map(|t| SETTLE.saturating_sub(t.elapsed()).as_millis() as i32)
    }

    /// дождались: что идёт до сих пор — видно
    fn settle(&mut self) -> Option<Vec<String>> {
        self.since = None;
        let now: Vec<String> = self.live.keys().cloned().collect();
        (now != self.shown).then(|| {
            self.shown = now.clone();
            now
        })
    }
}

fn cast(send: &dyn Fn(Value), list: &[String]) {
    // у старого Hyprland цели нет: монитор с фокусом
    let focused = || json("monitors").and_then(|m| m.as_array()?.iter().find(|m| m["focused"].as_bool() == Some(true))?["name"].as_str().map(str::to_string)).unwrap_or_default();
    let casts: Vec<Value> = list
        .iter()
        .enumerate()
        .map(|(i, t)| {
            let (kind, name) = t.split_once(',').unwrap_or(("", ""));
            let target = match (kind, addr(name)) {
                ("window", Some(a)) => json!({"Window": {"id": a}}),
                _ => json!({"Output": {"name": if name.is_empty() { focused() } else { name.to_string() }}}),
            };
            json!({"stream_id": i + 1, "session_id": i + 1, "kind": "Hyprland", "is_active": true, "target": target})
        })
        .collect();
    send(json!({"CastsChanged": {"casts": casts}}));
}

// ── действия ─────────────────────────────────────────────────────────────────

/// действие niri → запросы Hyprland (обычно один `dispatch`); нечем ответить — пусто
pub fn translate(n: &crate::niri::Niri, a: &Value, d: Dialect) -> Vec<String> {
    let Value::Object(m) = a else { return vec![] };
    let Some((k, v)) = m.iter().next() else { return vec![] };
    let win = || v["id"].as_u64().or(v["window_id"].as_u64()).map(selector);
    let lua = d == Dialect::Lua;
    let ws_sel = |w: &crate::niri::Ws| -> String { w.name.as_ref().map(|name| format!("name:{name}")).unwrap_or_else(|| (w.id as i64).to_string()) };
    let lua_ws = |s: &str| if s.parse::<i64>().is_ok() { s.to_string() } else { lua_str(s) };
    let one = |lua_expr: String, legacy: String| vec![if lua { format!("dispatch {lua_expr}") } else { format!("dispatch {legacy}") }];
    match k.as_str() {
        "FocusWindow" => win().map(|w| one(format!("hl.dsp.focus({{ window = {} }})", lua_str(&w)), format!("focuswindow {w}"))).unwrap_or_default(),
        "CloseWindow" => win().map(|w| one(format!("hl.dsp.window.close({{ window = {} }})", lua_str(&w)), format!("closewindow {w}"))).unwrap_or_default(),
        "ToggleWindowFloating" => win().map(|w| one(format!("hl.dsp.window.float({{ window = {}, action = \"toggle\" }})", lua_str(&w)), format!("togglefloating {w}"))).unwrap_or_default(),
        "CenterWindow" => win().map(|w| if lua { one(format!("hl.dsp.window.center({{ window = {} }})", lua_str(&w)), String::new()) } else { vec![format!("dispatch focuswindow {w}"), "dispatch centerwindow".into()] }).unwrap_or_default(),
        "FullscreenWindow" | "MaximizeWindowToEdges" => {
            let full = k == "FullscreenWindow";
            win().map(|w| if lua { one(format!("hl.dsp.window.fullscreen({{ window = {}, mode = \"{}\", action = \"toggle\" }})", lua_str(&w), if full { "fullscreen" } else { "maximized" }), String::new()) } else { vec![format!("dispatch focuswindow {w}"), format!("dispatch fullscreen {}", if full { 0 } else { 1 })] }).unwrap_or_default()
        }
        // у niri — колонка с фокусом: здесь развернуть окно с фокусом
        "MaximizeColumn" => one("hl.dsp.window.fullscreen({ mode = \"maximized\", action = \"toggle\" })".into(), "fullscreen 1".into()),
        "FocusWorkspace" => {
            let sel = if let Some(id) = v["reference"]["Id"].as_u64() {
                n.ws.iter().find(|w| w.id == id).map(ws_sel).unwrap_or_else(|| (id as i64).to_string())
            } else if let Some(idx) = v["reference"]["Index"].as_u64() {
                // номер у Hyprland общий: такого стола нет — Hyprland заведёт его на мониторе с фокусом
                let out = n.focused_output();
                let idx = idx as u32;
                n.ws.iter().find(|w| w.idx == idx && w.output == out).or_else(|| n.ws.iter().find(|w| w.idx == idx)).map(ws_sel).unwrap_or_else(|| idx.to_string())
            } else {
                return vec![];
            };
            one(format!("hl.dsp.focus({{ workspace = {} }})", lua_ws(&sel)), format!("workspace {sel}"))
        }
        "FocusWorkspacePrevious" => one("hl.dsp.focus({ workspace = \"previous\" })".into(), "workspace previous".into()),
        "FocusWorkspaceUp" | "FocusWorkspaceDown" => {
            let rel = if k == "FocusWorkspaceUp" { "m-1" } else { "m+1" };
            one(format!("hl.dsp.focus({{ workspace = \"{rel}\" }})"), format!("workspace {rel}"))
        }
        "FocusMonitor" => {
            let out = v["output"].as_str().unwrap_or("");
            if out.is_empty() {
                return vec![];
            }
            one(format!("hl.dsp.focus({{ monitor = {} }})", lua_str(out)), format!("focusmonitor {out}"))
        }
        "MoveWindowToWorkspace" => {
            let Some(w) = win() else { return vec![] };
            let sel = if let Some(id) = v["reference"]["Id"].as_u64() {
                n.ws.iter().find(|x| x.id == id).map(ws_sel).unwrap_or_else(|| (id as i64).to_string())
            } else {
                // номер стола у niri — на мониторе с фокусом; здесь стол с таким номером там же, иначе по номеру
                let idx = v["reference"]["Index"].as_u64().unwrap_or(1) as u32;
                let out = n.focused_output();
                n.ws.iter().find(|x| x.idx == idx && x.output == out).or_else(|| n.ws.iter().find(|x| x.idx == idx)).map(ws_sel).unwrap_or_else(|| idx.to_string())
            };
            move_to(&w, &sel, lua)
        }
        "MoveWindowToMonitor" => {
            let Some(w) = win() else { return vec![] };
            let out = v["output"].as_str().unwrap_or("");
            let Some(t) = n.active_ws(out) else { return vec![] };
            move_to(&w, &ws_sel(t), lua)
        }
        "SetWindowWidth" | "SetWindowHeight" => {
            let (Some(w), Some(by)) = (win(), v["change"]["AdjustFixed"].as_f64()) else { return vec![] };
            let (x, y) = if k == "SetWindowWidth" { (by, 0.0) } else { (0.0, by) };
            one(format!("hl.dsp.window.resize({{ window = {}, x = {x}, y = {y}, relative = true }})", lua_str(&w)), format!("resizewindowpixel {x} {y},{w}"))
        }
        "MoveFloatingWindow" => {
            let Some(w) = win() else { return vec![] };
            let (x, y) = (v["x"]["AdjustFixed"].as_f64().unwrap_or(0.0), v["y"]["AdjustFixed"].as_f64().unwrap_or(0.0));
            one(format!("hl.dsp.window.move({{ window = {}, x = {x}, y = {y}, relative = true }})", lua_str(&w)), format!("movewindowpixel {x} {y},{w}"))
        }
        "SwitchLayout" => vec![format!("switchxkblayout all {}", if v["layout"] == "Prev" { "prev" } else { "next" })],
        "Quit" => one("hl.dsp.exit()".into(), "exit".into()),
        "PowerOffMonitors" => one("hl.dsp.dpms({ action = \"off\" })".into(), "dpms off".into()),
        "PowerOnMonitors" => one("hl.dsp.dpms({ action = \"on\" })".into(), "dpms on".into()),
        // свернуть и вернуть (niri.rs для Hyprland шлёт эти два)
        "YamiMinimize" => win().map(|w| move_to(&w, MIN_WS, lua)).unwrap_or_default(),
        "YamiRestore" => {
            let Some(w) = win() else { return vec![] };
            let out = n.focused_output();
            let sel = n.active_ws(&out).map(ws_sel).unwrap_or_else(|| "1".into());
            let mut v = move_to(&w, &sel, lua);
            v.extend(one(format!("hl.dsp.focus({{ window = {} }})", lua_str(&w)), format!("focuswindow {w}")));
            v
        }
        _ => vec![],
    }
}

fn move_to(w: &str, ws: &str, lua: bool) -> Vec<String> {
    if lua {
        let sel = if ws.parse::<i64>().is_ok() { ws.to_string() } else { lua_str(ws) };
        vec![format!("dispatch hl.dsp.window.move({{ window = {}, workspace = {sel}, follow = false }})", lua_str(w))]
    } else {
        vec![format!("dispatch movetoworkspacesilent {ws},{w}")]
    }
}

/// выполнить переведённое (нить действий niri.rs); ошибку — в журнал
pub fn run(cmd: &str) {
    match request(cmd) {
        Some(r) if r.trim() == "ok" => {}
        Some(r) => eprintln!("hyprland: {cmd} → {}", r.trim()),
        None => eprintln!("hyprland: {cmd} → no answer"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn n() -> crate::niri::Niri {
        let mut n = crate::niri::Niri::default();
        n.ws = vec![
            crate::niri::Ws { id: 1, idx: 1, name: None, output: "DP-2".into(), active: true, focused: true, urgent: false },
            crate::niri::Ws { id: 7, idx: 1001, name: Some("web \"x\"".into()), output: "DP-2".into(), active: false, focused: false, urgent: false },
        ];
        n
    }

    #[test]
    fn actions_in_both_dialects() {
        let n = n();
        assert_eq!(translate(&n, &json!({"FocusWindow": {"id": 0x55aa}}), Dialect::Lua), vec!["dispatch hl.dsp.focus({ window = \"address:0x55aa\" })"]);
        assert_eq!(translate(&n, &json!({"FocusWindow": {"id": 0x55aa}}), Dialect::Legacy), vec!["dispatch focuswindow address:0x55aa"]);
        assert_eq!(translate(&n, &json!({"FocusWorkspace": {"reference": {"Id": 7}}}), Dialect::Lua), vec!["dispatch hl.dsp.focus({ workspace = \"name:web \\\"x\\\"\" })"]);
        assert_eq!(translate(&n, &json!({"FocusWorkspace": {"reference": {"Id": 1}}}), Dialect::Legacy), vec!["dispatch workspace 1"]);
        // пустое место «всегда N»: номер, которого нет, и прошлый стол
        assert_eq!(translate(&n, &json!({"FocusWorkspace": {"reference": {"Index": 4}}}), Dialect::Lua), vec!["dispatch hl.dsp.focus({ workspace = 4 })"]);
        assert_eq!(translate(&n, &json!({"FocusWorkspace": {"reference": {"Index": 1001}}}), Dialect::Legacy), vec!["dispatch workspace name:web \"x\""]);
        assert_eq!(translate(&n, &json!({"FocusWorkspacePrevious": {}}), Dialect::Lua), vec!["dispatch hl.dsp.focus({ workspace = \"previous\" })"]);
        assert_eq!(translate(&n, &json!({"ToggleOverview": {}}), Dialect::Lua), Vec::<String>::new());
        assert_eq!(translate(&n, &json!({"YamiMinimize": {"id": 16}}), Dialect::Lua), vec!["dispatch hl.dsp.window.move({ window = \"address:0x10\", workspace = \"special:yami\", follow = false })"]);
        assert_eq!(translate(&n, &json!({"YamiMinimize": {"id": 16}}), Dialect::Legacy), vec!["dispatch movetoworkspacesilent special:yami,address:0x10"]);
        assert_eq!(translate(&n, &json!({"MoveFloatingWindow": {"id": 16, "x": {"AdjustFixed": -3.0}, "y": {"AdjustFixed": 4.0}}}), Dialect::Legacy), vec!["dispatch movewindowpixel -3 4,address:0x10"]);
        assert_eq!(translate(&n, &json!({"SwitchLayout": {"layout": "Next"}}), Dialect::Lua), vec!["switchxkblayout all next"]);
        assert_eq!(translate(&n, &json!({"MoveWindowToWorkspace": {"window_id": 16, "reference": {"Id": 7}}}), Dialect::Lua), vec!["dispatch hl.dsp.window.move({ window = \"address:0x10\", workspace = \"name:web \\\"x\\\"\", follow = false })"]);
        assert!(translate(&n, &json!({"FocusMonitor": {"output": ""}}), Dialect::Legacy).is_empty());
        assert!(translate(&n, &json!({"StopCast": {"session_id": 1}}), Dialect::Lua).is_empty());
    }

    #[test]
    fn hyprland_answers_become_niri_words() {
        let clients = json!([
            {"address": "0x10", "mapped": true, "hidden": false, "at": [1930, 50], "size": [800, 600], "workspace": {"id": 2, "name": "2"}, "floating": true, "monitor": 1, "class": "kitty", "title": "t", "pid": 42, "focusHistoryID": 0},
            {"address": "0x20", "mapped": true, "hidden": false, "at": [0, 0], "size": [10, 10], "workspace": {"id": -99, "name": "special:yami"}, "floating": false, "monitor": 0, "class": "", "initialClass": "foot", "title": "", "pid": 43, "focusHistoryID": 3}
        ]);
        let wss = json!([{"id": 2, "name": "2", "monitor": "HDMI-A-1"}, {"id": -99, "name": "special:yami", "monitor": "DP-2"}, {"id": 5, "name": "chat", "monitor": "DP-2"}]);
        let mons = json!([{"id": 0, "name": "DP-2", "x": 0, "y": 0, "focused": false, "activeWorkspace": {"id": 5}}, {"id": 1, "name": "HDMI-A-1", "x": 1920, "y": 0, "focused": true, "activeWorkspace": {"id": 2}}]);
        let (ws, wins) = model(&clients, &wss, &mons, 0x10, &HashSet::from([0x10]));
        assert_eq!(ws.len(), 2);
        assert_eq!(ws[0]["is_focused"], true);
        assert_eq!(ws[1]["name"], "chat");
        assert_eq!(wins[0]["layout"]["tile_pos_in_workspace_view"], json!([10.0, 50.0]));
        assert_eq!(wins[0]["is_focused"], true);
        assert_eq!(wins[1]["app_id"], "foot");
        assert_eq!(wins[1]["workspace_id"], Value::Null);
        assert_eq!(wins[1]["is_minimized"], true);
        // Hyprland 0.57: у именованного стола нет id — только address и name (у окна на нём и у монитора тоже)
        let clients = json!([{"address": "0x30", "mapped": true, "hidden": false, "at": [0, 0], "size": [10, 10], "workspace": {"address": "web", "type": "normal", "name": "web"}, "floating": false, "monitor": 0, "class": "firefox", "title": "w", "pid": 44, "focusHistoryID": 0}]);
        let wss = json!([{"address": "1", "id": 1, "type": "normal", "name": "1", "monitor": "DP-2"}, {"address": "web", "type": "normal", "name": "web", "monitor": "DP-2"}]);
        let mons = json!([{"id": 0, "name": "DP-2", "x": 0, "y": 0, "focused": true, "activeWorkspace": {"address": "web", "type": "normal", "name": "web"}, "specialWorkspace": {"address": "", "type": "", "name": ""}}]);
        let (ws, wins) = model(&clients, &wss, &mons, 0x30, &HashSet::new());
        assert_eq!(ws.len(), 2);
        assert_eq!((ws[1]["name"].as_str(), ws[1]["is_active"].as_bool(), ws[0]["is_active"].as_bool()), (Some("web"), Some(true), Some(false)));
        assert_eq!(wins[0]["workspace_id"], ws[1]["id"]);
        let mut due = Due::default();
        let mut u = HashSet::new();
        classify("activelayout>>at-translated-set-2-keyboard,Russian", &mut due, &mut u);
        classify("screencast>>1,0", &mut due, &mut u);
        classify("screencastv2>>1,monitor,DP-2", &mut due, &mut u);
        classify("windowtitlev2>>55aa,vim: a, b", &mut due, &mut u);
        assert!(due.kb && due.cast1 == [true] && due.cast2 == [(true, "monitor,DP-2".to_string())] && !due.state);
        assert_eq!(due.titles, vec![(0x55aa, "vim: a, b".to_string())]);
        // кнопка «свернуть» программы: последнее слово за окно — последнее событие
        classify("minimized>>55aa,1", &mut due, &mut u);
        classify("minimized>>0x77bb,1", &mut due, &mut u);
        classify("minimized>>55aa,0", &mut due, &mut u);
        assert!(due.state);
        assert_eq!(due.min, vec![(0x77bb, true), (0x55aa, false)]);
    }

    #[test]
    fn a_screenshot_is_not_a_stream() {
        let on = |t: &str| (true, t.to_string());
        let off = |t: &str| (false, t.to_string());
        let mut c = Casts::default();
        // снимок: начался и кончился, пока ждали, — шелл ничего не видел
        assert_eq!(c.note(vec![on("monitor,DP-2")]), None);
        assert!(c.wait_ms().is_some());
        assert_eq!(c.note(vec![off("monitor,DP-2")]), None);
        assert_eq!(c.wait_ms(), None);
        // трансляция: дождалась — видна
        assert_eq!(c.note(vec![on("monitor,DP-2")]), None);
        assert_eq!(c.settle(), Some(vec!["monitor,DP-2".to_string()]));
        // снимок посреди трансляции её не гасит
        assert_eq!(c.note(vec![on("monitor,DP-2")]), None);
        assert_eq!(c.note(vec![off("monitor,DP-2")]), None);
        assert_eq!(c.note(vec![off("monitor,DP-2")]), Some(vec![]));
    }
}
