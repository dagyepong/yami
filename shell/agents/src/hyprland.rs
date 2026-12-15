// Глобальные клавиши приложений под Hyprland (их сеансы и разрешения — shortcuts.rs). Каждая привязка —
// ярлык протокола Hyprland hyprland_global_shortcuts_v1 (app_id «yami-agents», id — номер привязки) и
// привязка на лету по .socket.sock: Lua (≥ 0.55) — `eval hl.bind(клавиши, hl.dsp.global("yami-agents:N"),
// { non_consuming = true })`, старый — `keyword bindn …, global, yami-agents:N`. Клавиша доходит до окна,
// под замком Hyprland её не берёт; нажатие и отпускание приходят событиями ярлыка (отпускание — даже
// когда модификатор отпустили первым). Перечитав конфиг, Hyprland забывает привязки на лету
// (configreloaded в .socket2.sock) — ставим их снова. Своя нить: своё соединение Wayland и calloop.

use crate::shortcuts::Shared;
use calloop::channel::{channel, Event, Sender};
use calloop::EventLoop;
use calloop_wayland_source::WaylandSource;
use std::collections::BTreeMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::time::Duration;
use wayland_client::globals::{registry_queue_init, GlobalListContents};
use wayland_client::protocol::wl_registry;
use wayland_client::{Connection, Dispatch, QueueHandle};

#[allow(dead_code, non_camel_case_types, non_upper_case_globals, unused_imports, clippy::all)]
mod proto {
    use wayland_client;
    use wayland_client::backend as wayland_backend;
    pub mod __interfaces {
        use wayland_client::backend as wayland_backend;
        wayland_scanner::generate_interfaces!("protocols/hyprland-global-shortcuts-v1.xml");
    }
    use self::__interfaces::*;
    wayland_scanner::generate_client_code!("protocols/hyprland-global-shortcuts-v1.xml");
}
use proto::{hyprland_global_shortcut_v1 as sc, hyprland_global_shortcuts_manager_v1 as scm};

/// уникальный непредсказуемый app_id ярлыков у Hyprland: чужой клиент не сможет заранее занять
/// имя (зная PID из /proc) и уронить нить протокольной ошибкой `already_taken`
fn app_id() -> &'static str {
    static ID: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    ID.get_or_init(|| {
        let mut rnd = [0u8; 8];
        if let Ok(mut f) = std::fs::File::open("/dev/urandom") {
            let _ = std::io::Read::read_exact(&mut f, &mut rnd);
        }
        let tok = u64::from_ne_bytes(rnd);
        format!("yami-agents-{}-{tok:016x}", std::process::id())
    })
}

enum Ev {
    /// привязки поменялись (shortcuts.rs)
    Sync,
    /// Hyprland перечитал конфиг: привязок на лету у него больше нет
    Reloaded,
}

/// толкнуть нить: привязки поменялись
pub struct Poke(Sender<Ev>);

impl Poke {
    pub fn poke(&self) {
        let _ = self.0.send(Ev::Sync);
    }
}

struct K {
    st: Shared,
    bus: zbus::Connection,
    wl: Connection,
    qh: QueueHandle<K>,
    mgr: scm::HyprlandGlobalShortcutsManagerV1,
    /// номер привязки → её ярлык у Hyprland
    have: BTreeMap<u32, sc::HyprlandGlobalShortcutV1>,
    /// что стоит у Hyprland: (клавиши, номер, подпись)
    bound: Vec<(Combo, u32, String)>,
}

pub fn start(bus: zbus::Connection, st: Shared) -> Poke {
    let (tx, rx) = channel::<Ev>();
    let events = tx.clone();
    let _ = std::thread::Builder::new().name("hyprland-keys".into()).spawn(move || run(bus, st, rx, events));
    Poke(tx)
}

fn run(bus: zbus::Connection, st: Shared, rx: calloop::channel::Channel<Ev>, events: Sender<Ev>) {
    let Ok(wl) = Connection::connect_to_env() else { return eprintln!("yami-agents: shortcuts: no Wayland display") };
    let Ok((globals, queue)) = registry_queue_init::<K>(&wl) else { return };
    let qh = queue.handle();
    let Ok(mgr) = globals.bind::<scm::HyprlandGlobalShortcutsManagerV1, _, _>(&qh, 1..=1, ()) else {
        return eprintln!("yami-agents: shortcuts: this Hyprland has no hyprland_global_shortcuts_manager_v1");
    };
    let Ok(mut el) = EventLoop::<K>::try_new() else { return };
    if WaylandSource::new(wl.clone(), queue).insert(el.handle()).is_err() {
        return;
    }
    let _ = el.handle().insert_source(rx, |e, _, k: &mut K| match e {
        Event::Msg(Ev::Sync) => k.sync(false),
        Event::Msg(Ev::Reloaded) => k.sync(true),
        Event::Closed => {}
    });
    let _ = std::thread::Builder::new().name("hyprland-events".into()).spawn(move || reloads(events));
    let mut k = K { st, bus, wl, qh, mgr, have: BTreeMap::new(), bound: vec![] };
    // как после перечитывания: снять, что поставил прошлый процесс (--reload), и поставить своё
    k.sync(true);
    // соединение с Hyprland оборвалось (он вышел) — вместе с ним и мы: yami-agents уйдёт следом
    while el.dispatch(None, &mut k).is_ok() {}
}

/// .socket2.sock: после «configreloaded» привязки ставятся заново (читаем байтами, не-UTF-8 не рвёт поток)
fn reloads(tx: Sender<Ev>) {
    let Some(d) = dir() else { return };
    let Ok(s) = UnixStream::connect(d.join(".socket2.sock")) else { return };
    let mut rd = BufReader::new(s);
    let mut buf = Vec::new();
    loop {
        buf.clear();
        match rd.read_until(b'\n', &mut buf) {
            Ok(0) | Err(_) => return,
            Ok(_) => {
                if buf.starts_with(b"configreloaded>>") && tx.send(Ev::Reloaded).is_err() {
                    return;
                }
            }
        }
    }
}

impl K {
    fn sync(&mut self, reloaded: bool) {
        let want: Vec<(Combo, u32, String)> = crate::shortcuts::wanted(&self.st).into_iter().map(|(n, code, mods, label)| (Combo { code, mods }, n, label)).collect();
        // ярлыки протокола: лишние долой, новые зарегистрировать
        self.have.retain(|n, s| {
            let keep = want.iter().any(|w| w.1 == *n);
            if !keep {
                s.destroy();
            }
            keep
        });
        for (_, n, label) in &want {
            if !self.have.contains_key(n) {
                // лимит Wayland-сообщения 4 КБ: длинное описание не должно ронять сокет
                let mut desc = label.clone();
                if desc.len() > 256 {
                    let mut end = 256;
                    while !desc.is_char_boundary(end) {
                        end -= 1;
                    }
                    desc.truncate(end);
                }
                let s = self.mgr.register_shortcut(n.to_string(), app_id().to_string(), desc, String::new(), &self.qh, *n);
                self.have.insert(*n, s);
            }
        }
        let _ = self.wl.flush();
        if reloaded || want != self.bound {
            set_binds(if reloaded { &[] } else { &self.bound }, &want);
            self.bound = want;
        }
    }
}

impl Dispatch<sc::HyprlandGlobalShortcutV1, u32> for K {
    fn event(k: &mut K, _: &sc::HyprlandGlobalShortcutV1, e: sc::Event, n: &u32, _: &Connection, _: &QueueHandle<K>) {
        let pressed = matches!(e, sc::Event::Pressed { .. });
        crate::shortcuts::hyprland_hit(&k.bus, &k.st, *n, pressed);
    }
}

impl Dispatch<wl_registry::WlRegistry, GlobalListContents> for K {
    fn event(_: &mut K, _: &wl_registry::WlRegistry, _: wl_registry::Event, _: &GlobalListContents, _: &Connection, _: &QueueHandle<K>) {}
}

wayland_client::delegate_noop!(K: ignore scm::HyprlandGlobalShortcutsManagerV1);

// ── привязки у Hyprland ──────────────────────────────────────────────────────

/// клавиша по коду: раскладка (русская) не мешает
#[derive(Clone, Copy, PartialEq, Debug)]
struct Combo {
    /// evdev
    code: u32,
    /// shortcuts::MODS: Shift 1, Ctrl 4, Alt 8, Super 64
    mods: u32,
}

impl Combo {
    fn mods(&self) -> Vec<&'static str> {
        [(64, "SUPER"), (4, "CTRL"), (8, "ALT"), (1, "SHIFT")].iter().filter(|m| self.mods & m.0 != 0).map(|m| m.1).collect()
    }

    /// для hl.bind: «ALT + code:52»; xkb-код = evdev + 8
    fn lua(&self) -> String {
        let mut p = self.mods();
        let key = format!("code:{}", self.code + 8);
        p.push(&key);
        p.join(" + ")
    }

    /// для старого `keyword bindn`: «ALT SHIFT,code:52»
    fn legacy(&self) -> String {
        format!("{},code:{}", self.mods().join(" "), self.code + 8)
    }
}

/// поставить привязки want вместо old (old пусто — у Hyprland их уже нет: перечитал конфиг)
fn set_binds(old: &[(Combo, u32, String)], want: &[(Combo, u32, String)]) {
    let app = app_id();
    if lua() {
        // сначала снимаем прошлые, затем ставим порциями (ограниченный буфер .socket.sock Hyprland)
        let send_eval = |code: &str| {
            if let Some(r) = request(&format!("eval {code}")).filter(|r| r.trim() != "ok") {
                eprintln!("yami-agents: shortcuts: {}", r.trim());
            }
        };
        let mut batch = String::from("for _, k in pairs(yami_agents_keys or {}) do pcall(function() k:remove() end) end yami_agents_keys = {}");
        for (c, n, label) in want {
            let short: String = label.chars().take(64).collect();
            let stmt = format!(
                " pcall(function() yami_agents_keys[#yami_agents_keys + 1] = hl.bind({}, hl.dsp.global(\"{app}:{n}\"), {{ non_consuming = true, description = {} }}) end)",
                lua_str(&c.lua()),
                lua_str(&short)
            );
            if batch.len() + stmt.len() > 3000 {
                send_eval(&batch);
                batch.clear();
            }
            batch += &stmt;
        }
        if !batch.is_empty() {
            send_eval(&batch);
        }
        return;
    }
    // старый Hyprland снимает привязку только по клавишам: не снимаем комбо, ещё нужное другой привязке
    for (c, ..) in old.iter().filter(|o| !want.iter().any(|w| w.0 == o.0)) {
        let _ = request(&format!("keyword unbind {}", c.legacy()));
    }
    for (c, n, _) in want.iter().filter(|w| !old.iter().any(|o| o.0 == w.0 && o.1 == w.1)) {
        let _ = request(&format!("keyword bindn {},global,{app}:{n}", c.legacy()));
    }
}

// ── сокеты Hyprland (как у шелла в hypr.rs) ──────────────────────────────────

fn dir() -> Option<PathBuf> {
    let sig = std::env::var("HYPRLAND_INSTANCE_SIGNATURE").ok().filter(|s| !s.is_empty() && s != "." && s != ".." && !s.contains(['/', '\0']))?;
    Some(yami_px::paths::runtime_dir()?.join("hypr").join(sig)).filter(|p| p.is_dir())
}

/// запрос по .socket.sock: Hyprland отвечает и закрывает
fn request(cmd: &str) -> Option<String> {
    let mut s = UnixStream::connect(dir()?.join(".socket.sock")).ok()?;
    let _ = s.set_read_timeout(Some(Duration::from_secs(2)));
    let _ = s.set_write_timeout(Some(Duration::from_secs(2)));
    s.write_all(cmd.as_bytes()).ok()?;
    let mut out = String::new();
    s.read_to_string(&mut out).ok()?;
    Some(out)
}

/// Hyprland ≥ 0.55 (Lua): пустое Lua-действие проходит
fn lua() -> bool {
    static L: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *L.get_or_init(|| request("dispatch hl.dsp.no_op()").is_some_and(|r| r.trim() == "ok"))
}

/// строка для Lua в двойных кавычках
fn lua_str(s: &str) -> String {
    let mut o = String::with_capacity(s.len() + 2);
    o.push('"');
    for c in s.chars() {
        match c {
            '\\' => o.push_str("\\\\"),
            '"' => o.push_str("\\\""),
            c if c.is_control() => o.push(' '),
            c => o.push(c),
        }
    }
    o.push('"');
    o
}

#[cfg(test)]
mod tests {
    use super::Combo;

    #[test]
    fn combos() {
        assert_eq!(Combo { code: 44, mods: 0 }.lua(), "code:52");
        assert_eq!(Combo { code: 44, mods: 8 | 1 }.lua(), "ALT + SHIFT + code:52");
        assert_eq!(Combo { code: 183, mods: 64 }.legacy(), "SUPER,code:191");
        assert_eq!(Combo { code: 44, mods: 0 }.legacy(), ",code:52");
        assert_eq!(super::lua_str("a \"b\"\n\\"), "\"a \\\"b\\\" \\\\\"");
    }
}
