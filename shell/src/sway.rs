// sway (и всё, что говорит его i3-ipc: $SWAYSOCK). Сообщение — «i3-ipc», длина и тип (u32, свой порядок
// байт) и JSON. Нить событий подписана на workspace, window и input; после пачки событий спрашивает дерево,
// столы и клавиатуры и шлёт шеллу то же, что прислал бы niri. Действия niri переводятся в команды sway
// ([con_id=N] focus …). Свёрнутое окно уезжает в scratchpad: окна там — «свёрнутые».

use serde_json::{json, Value};
use std::collections::HashSet;
use std::io::{Read, Write};
use std::os::unix::net::UnixStream;
use std::time::Duration;

const RUN_COMMAND: u32 = 0;
const GET_WORKSPACES: u32 = 1;
const SUBSCRIBE: u32 = 2;
const GET_TREE: u32 = 4;
const GET_INPUTS: u32 = 100;

fn socket() -> Option<String> {
    std::env::var("SWAYSOCK").ok().or_else(|| std::env::var("I3SOCK").ok()).filter(|s| !s.is_empty())
}

fn put(s: &mut UnixStream, kind: u32, body: &str) -> std::io::Result<()> {
    let mut m = Vec::with_capacity(14 + body.len());
    m.extend_from_slice(b"i3-ipc");
    m.extend_from_slice(&(body.len() as u32).to_ne_bytes());
    m.extend_from_slice(&kind.to_ne_bytes());
    m.extend_from_slice(body.as_bytes());
    s.write_all(&m)
}

/// одно сообщение: (тип, JSON); больше 64 МБ — не ответ sway
fn take(s: &mut UnixStream) -> Option<(u32, Value)> {
    let mut h = [0u8; 14];
    s.read_exact(&mut h).ok()?;
    if &h[..6] != b"i3-ipc" {
        return None;
    }
    let len = u32::from_ne_bytes(h[6..10].try_into().ok()?) as usize;
    let kind = u32::from_ne_bytes(h[10..14].try_into().ok()?);
    if len > 64 << 20 {
        return None;
    }
    let mut b = vec![0u8; len];
    s.read_exact(&mut b).ok()?;
    let v = serde_json::from_slice(&b).or_else(|_| serde_json::from_str(&String::from_utf8_lossy(&b))).ok()?;
    Some((kind, v))
}

pub fn request(kind: u32, body: &str) -> Option<Value> {
    let mut s = UnixStream::connect(socket()?).ok()?;
    let _ = s.set_read_timeout(Some(Duration::from_secs(2)));
    let _ = s.set_write_timeout(Some(Duration::from_secs(2)));
    put(&mut s, kind, body).ok()?;
    take(&mut s).map(|(_, v)| v)
}

/// команда sway; true — все её части прошли
pub fn run(cmd: &str) -> bool {
    let Some(v) = request(RUN_COMMAND, cmd) else { return false };
    let ok = v.as_array().is_some_and(|a| a.iter().all(|r| r["success"].as_bool() == Some(true)));
    if !ok {
        eprintln!("sway: {cmd} → {v}");
    }
    ok
}

/// строка в кавычках для команды sway (управляющие знаки — прочь: перевод строки начал бы новую команду)
pub fn quote(s: &str) -> String {
    let s: String = s.chars().filter(|c| !c.is_control()).collect();
    format!("\"{}\"", s.replace('\\', "\\\\").replace('"', "\\\""))
}

/// app-id окна с фокусом и полноэкранное ли оно
pub fn focused_app() -> (String, bool) {
    let Some(t) = request(GET_TREE, "") else { return (String::new(), false) };
    let mut out = (String::new(), false);
    walk(&t, &mut |n, _, _, _| {
        if n["focused"].as_bool() == Some(true) && (n["pid"].is_u64() || n["window"].is_u64()) {
            out = (app_of(n), n["fullscreen_mode"].as_u64().unwrap_or(0) > 0);
        }
    });
    out
}

fn app_of(n: &Value) -> String {
    n["app_id"].as_str().filter(|s| !s.is_empty()).or(n["window_properties"]["class"].as_str()).unwrap_or("").to_string()
}

type WalkFn<'a> = &'a mut dyn FnMut(&Value, &str, bool, (f64, f64));

/// обход дерева: узел, имя стола, floating ли он и смещение (ox, oy) родительского монитора
fn walk(n: &Value, f: WalkFn<'_>) {
    fn go(n: &Value, ws: &str, fl: bool, out_pos: (f64, f64), f: WalkFn<'_>) {
        let out_pos = if n["type"] == "output" {
            (n["rect"]["x"].as_f64().unwrap_or(0.0), n["rect"]["y"].as_f64().unwrap_or(0.0))
        } else {
            out_pos
        };
        let ws = if n["type"] == "workspace" { n["name"].as_str().unwrap_or("") } else { ws };
        f(n, ws, fl, out_pos);
        // вложенные узлы внутри floating_nodes сохраняют флаг fl
        for c in n["nodes"].as_array().into_iter().flatten() {
            go(c, ws, fl, out_pos, f);
        }
        for c in n["floating_nodes"].as_array().into_iter().flatten() {
            go(c, ws, true, out_pos, f);
        }
    }
    go(n, "", false, (0.0, 0.0), f)
}

/// нить: подписка на события; при обрыве — заново через секунду
pub fn spawn_stream(send: impl Fn(Value) + Send + 'static) {
    let _ = std::thread::Builder::new().name("sway-events".into()).spawn(move || loop {
        if let Some(mut s) = socket().and_then(|p| UnixStream::connect(p).ok()) {
            let _ = s.set_read_timeout(Some(Duration::from_secs(2)));
            let _ = s.set_write_timeout(Some(Duration::from_secs(2)));
            let subscribed = put(&mut s, SUBSCRIBE, r#"["workspace","window","input","output"]"#).is_ok()
                && take(&mut s).is_some_and(|(_, v)| v["success"].as_bool() == Some(true));
            let _ = s.set_read_timeout(None);
            if subscribed {
                let mut known: Option<HashSet<u64>> = None;
                refresh(&send, &mut known);
                keyboard(&send, false);
                let fd = std::os::fd::AsRawFd::as_raw_fd(&s);
                while let Some((kind, ev)) = take(&mut s) {
                    let (mut state, mut kb) = (false, false);
                    let mut note = |kind: u32, ev: &Value| match kind & 0x7fff_ffff {
                        0x15 => kb |= ev["change"] == "xkb_layout" || ev["change"] == "xkb_keymap",
                        _ => state = true,
                    };
                    note(kind, &ev);
                    // пачка событий за 30 мс (но не дольше 120 мс / 64 событий) — один запрос дерева
                    let batch_end = std::time::Instant::now() + Duration::from_millis(120);
                    let mut n_ev = 1usize;
                    while n_ev < 64 && std::time::Instant::now() < batch_end && readable(fd, 30) {
                        let Some((k, e)) = take(&mut s) else { break };
                        note(k, &e);
                        n_ev += 1;
                    }
                    if state {
                        refresh(&send, &mut known);
                    }
                    if kb {
                        keyboard(&send, true);
                    }
                }
            }
        }
        std::thread::sleep(Duration::from_secs(1));
    });
}

fn readable(fd: i32, ms: i32) -> bool {
    let mut p = libc::pollfd { fd, events: libc::POLLIN, revents: 0 };
    // SAFETY: один pollfd на стеке
    unsafe { libc::poll(&mut p, 1, ms) > 0 }
}

fn refresh(send: &dyn Fn(Value), known: &mut Option<HashSet<u64>>) {
    let (Some(tree), Some(wss)) = (request(GET_TREE, ""), request(GET_WORKSPACES, "")) else { return };
    let (ws, wins) = model(&tree, &wss);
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

/// дерево и столы sway → (столы, окна) словами niri
fn model(tree: &Value, wss: &Value) -> (Vec<Value>, Vec<Value>) {
    let mut ws = vec![];
    let mut ids: Vec<(String, u64)> = vec![];
    let mut named = 0u32;
    for w in wss.as_array().into_iter().flatten() {
        let (Some(id), Some(name)) = (w["id"].as_u64(), w["name"].as_str()) else { continue };
        let idx = match w["num"].as_i64() {
            Some(n) if n >= 0 => n as u32,
            _ => {
                named += 1;
                1000 + named
            }
        };
        let numbered = w["num"].as_i64().is_some_and(|n| n >= 0 && n.to_string() == name);
        ids.push((name.to_string(), id));
        ws.push(json!({
            "id": id, "idx": idx, "name": if numbered { Value::Null } else { json!(name) }, "output": w["output"].as_str().unwrap_or(""),
            "is_active": w["visible"].as_bool().unwrap_or(false), "is_focused": w["focused"].as_bool().unwrap_or(false), "is_urgent": w["urgent"].as_bool().unwrap_or(false),
        }));
    }
    // окна; порядок фокуса — по месту в focus-списках не узнать дёшево: фокус — самый свежий
    let mut wins = vec![];
    let mut order = 0.0;
    walk(tree, &mut |n, wsname, floating, (ox, oy)| {
        // XWayland-окна иногда не имеют _NET_WM_PID, но имеют X11 window id
        if !(n["pid"].is_u64() || n["window"].is_u64()) || !(n["type"] == "con" || n["type"] == "floating_con") {
            return;
        }
        let Some(id) = n["id"].as_u64() else { return };
        order += 1.0;
        let scratch = wsname == "__i3_scratch";
        let r = &n["rect"];
        let (x, y, w, h) = (r["x"].as_f64().unwrap_or(0.0) - ox, r["y"].as_f64().unwrap_or(0.0) - oy, r["width"].as_f64().unwrap_or(0.0), r["height"].as_f64().unwrap_or(0.0));
        let focused = n["focused"].as_bool().unwrap_or(false);
        let mut layout = json!({"tile_size": [w, h]});
        if floating {
            layout["tile_pos_in_workspace_view"] = json!([x, y]);
        } else {
            layout["pos_in_scrolling_layout"] = json!([(x.max(0.0) as u32) + 1, ((y.max(0.0) / 4.0) as u32) + 1]);
        }
        wins.push(json!({
            "id": id, "title": n["name"].as_str().unwrap_or(""), "app_id": app_of(n),
            "workspace_id": if scratch { Value::Null } else { ids.iter().find(|(name, _)| name == wsname).map(|(_, i)| json!(i)).unwrap_or(Value::Null) },
            "is_floating": floating, "is_focused": focused, "is_urgent": n["urgent"].as_bool().unwrap_or(false),
            "is_fullscreen": n["fullscreen_mode"].as_u64().unwrap_or(0) > 0, "pid": n["pid"].as_u64(),
            "focus_timestamp": {"secs": if focused { 1e9 } else { order }, "nanos": 0}, "layout": layout, "is_minimized": scratch,
        }));
    });
    (ws, wins)
}

fn keyboard(send: &dyn Fn(Value), switched: bool) {
    let Some(v) = request(GET_INPUTS, "") else { return };
    // пропускаем виртуальные клавиатуры без раскладок (например Power Button)
    let Some(k) = v.as_array().and_then(|a| a.iter().find(|i| i["type"] == "keyboard" && i["xkb_layout_names"].as_array().is_some_and(|l| !l.is_empty()))) else { return };
    let names: Vec<String> = k["xkb_layout_names"].as_array().into_iter().flatten().filter_map(|s| s.as_str().map(String::from)).collect();
    let idx = k["xkb_active_layout_index"].as_u64().unwrap_or(0);
    send(json!({"KeyboardLayoutsChanged": {"keyboard_layouts": {"names": names, "current_idx": idx}}}));
    if switched {
        send(json!({"KeyboardLayoutSwitched": {"idx": idx}}));
    }
}

/// действие niri → команда sway; нечем ответить — пусто
pub fn translate(n: &crate::niri::Niri, a: &Value) -> Option<String> {
    let Value::Object(m) = a else { return None };
    let (k, v) = m.iter().next()?;
    let con = || v["id"].as_u64().or(v["window_id"].as_u64()).map(|i| format!("[con_id={i}]"));
    let ws_name = |w: &crate::niri::Ws| w.name.clone().unwrap_or_else(|| w.idx.to_string());
    Some(match k.as_str() {
        "FocusWindow" => format!("{} focus", con()?),
        "CloseWindow" => format!("{} kill", con()?),
        "ToggleWindowFloating" => format!("{} floating toggle", con()?),
        "CenterWindow" => format!("{} move position center", con()?),
        "FullscreenWindow" => format!("{} fullscreen toggle", con()?),
        "FocusWorkspace" => match v["reference"]["Id"].as_u64() {
            Some(id) => format!("workspace {}", quote(&ws_name(n.ws.iter().find(|w| w.id == id)?))),
            // пустое место «всегда N»: стол с этим номером, sway заведёт его сам
            None => format!("workspace number {}", v["reference"]["Index"].as_u64()?),
        },
        "FocusWorkspacePrevious" => "workspace back_and_forth".into(),
        "FocusWorkspaceUp" => "workspace prev_on_output".into(),
        "FocusWorkspaceDown" => "workspace next_on_output".into(),
        "FocusMonitor" => format!("focus output {}", quote(v["output"].as_str()?)),
        "MoveWindowToWorkspace" => {
            if let Some(id) = v["reference"]["Id"].as_u64() {
                let name = ws_name(n.ws.iter().find(|w| w.id == id)?);
                format!("{} move container to workspace {}", con()?, quote(&name))
            } else {
                let idx = v["reference"]["Index"].as_u64()? as u32;
                let win_out = v["window_id"].as_u64().or(v["id"].as_u64()).and_then(|wid| n.win(wid)).and_then(|w| w.ws).and_then(|wsid| n.ws.iter().find(|x| x.id == wsid)).map(|x| x.output.clone());
                let out = win_out.unwrap_or_else(|| n.focused_output());
                let name = n.ws.iter().find(|x| x.idx == idx && x.output == out).or_else(|| n.ws.iter().find(|x| x.idx == idx)).map(ws_name).unwrap_or_else(|| idx.to_string());
                format!("{} move container to workspace {}", con()?, quote(&name))
            }
        }
        "MoveWindowToMonitor" => format!("{} move container to output {}", con()?, quote(v["output"].as_str()?)),
        "SetWindowWidth" | "SetWindowHeight" => {
            let by = v["change"]["AdjustFixed"].as_f64()?;
            let dim = if k == "SetWindowWidth" { "width" } else { "height" };
            format!("{} resize {} {dim} {} px", con()?, if by < 0.0 { "shrink" } else { "grow" }, by.abs().round())
        }
        "MoveFloatingWindow" => {
            let (x, y) = (v["x"]["AdjustFixed"].as_f64().unwrap_or(0.0).round(), v["y"]["AdjustFixed"].as_f64().unwrap_or(0.0).round());
            let c = con()?;
            let mut parts = vec![];
            if x != 0.0 {
                parts.push(format!("{c} move {} {} px", if x < 0.0 { "left" } else { "right" }, x.abs()));
            }
            if y != 0.0 {
                parts.push(format!("{c} move {} {} px", if y < 0.0 { "up" } else { "down" }, y.abs()));
            }
            if parts.is_empty() {
                return None;
            }
            parts.join(", ")
        }
        "SwitchLayout" => format!("input type:keyboard xkb_switch_layout {}", if v["layout"] == "Prev" { "prev" } else { "next" }),
        "Quit" => "exit".into(),
        "PowerOffMonitors" => "output * power off".into(),
        "PowerOnMonitors" => "output * power on".into(),
        "YamiMinimize" => format!("{} move scratchpad", con()?),
        // из scratchpad окно приходит плавающим: было в раскладке — туда же
        "YamiRestore" => {
            let c = con()?;
            let tile = if v["floating"].as_bool() == Some(true) { String::new() } else { format!(", {c} floating disable") };
            format!("{c} move container to workspace current{tile}, {c} focus")
        }
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sway_words() {
        let mut n = crate::niri::Niri::default();
        n.ws = vec![crate::niri::Ws { id: 4, idx: 2, name: None, output: "DP-1".into(), active: true, focused: true, urgent: false }];
        assert_eq!(translate(&n, &json!({"FocusWindow": {"id": 9}})).as_deref(), Some("[con_id=9] focus"));
        assert_eq!(translate(&n, &json!({"FocusWorkspace": {"reference": {"Id": 4}}})).as_deref(), Some("workspace \"2\""));
        assert_eq!(translate(&n, &json!({"FocusWorkspace": {"reference": {"Index": 5}}})).as_deref(), Some("workspace number 5"));
        assert_eq!(translate(&n, &json!({"FocusWorkspacePrevious": {}})).as_deref(), Some("workspace back_and_forth"));
        assert_eq!(translate(&n, &json!({"SetWindowWidth": {"id": 9, "change": {"AdjustFixed": -12.0}}})).as_deref(), Some("[con_id=9] resize shrink width 12 px"));
        assert_eq!(translate(&n, &json!({"YamiRestore": {"id": 9, "floating": false}})).as_deref(), Some("[con_id=9] move container to workspace current, [con_id=9] floating disable, [con_id=9] focus"));
        let tree = json!({"type": "root", "nodes": [{"type": "output", "nodes": [
            {"type": "workspace", "name": "1", "nodes": [{"type": "con", "id": 9, "pid": 5, "app_id": "foot", "name": "~", "focused": true, "rect": {"x": 0, "y": 0, "width": 9, "height": 9}}], "floating_nodes": []},
            {"type": "workspace", "name": "__i3_scratch", "nodes": [], "floating_nodes": [{"type": "floating_con", "id": 11, "pid": 6, "app_id": null, "window_properties": {"class": "Steam"}, "name": "s", "rect": {}}]}
        ]}]});
        let wss = json!([{"id": 4, "num": 1, "name": "1", "output": "DP-1", "visible": true, "focused": true, "urgent": false}]);
        let (ws, wins) = model(&tree, &wss);
        assert_eq!(ws[0]["idx"], 1);
        assert_eq!(wins[0]["workspace_id"], 4);
        assert_eq!(wins[1]["app_id"], "Steam");
        assert_eq!(wins[1]["is_minimized"], true);
        assert_eq!(translate(&n, &json!({"MoveFloatingWindow": {"id": 9, "x": {"AdjustFixed": 0.0}, "y": {"AdjustFixed": 15.0}}})).as_deref(), Some("[con_id=9] move down 15 px"));
        assert_eq!(translate(&n, &json!({"MoveFloatingWindow": {"id": 9, "x": {"AdjustFixed": 0.0}, "y": {"AdjustFixed": 0.0}}})), None);
        assert_eq!(quote("a; \"b\"\nc"), "\"a; \\\"b\\\"c\"");
    }

    /// реальный обмен по i3-ipc через UnixListener: бинарный заголовок, GET_TREE, GET_INPUTS, RUN_COMMAND и SUBSCRIBE
    #[test]
    fn mock_sway_ipc_roundtrip() {
        use std::os::unix::net::UnixListener;
        let dir = yami_px::paths::private_tmp("yami-sway-ipc").unwrap();
        let sock = dir.join("sway.sock");
        let listener = UnixListener::bind(&sock).unwrap();
        let srv = std::thread::spawn(move || {
            let read_raw = |s: &mut UnixStream| -> Option<(u32, String)> {
                let mut h = [0u8; 14];
                s.read_exact(&mut h).ok()?;
                assert_eq!(&h[..6], b"i3-ipc");
                let len = u32::from_ne_bytes([h[6], h[7], h[8], h[9]]) as usize;
                let kind = u32::from_ne_bytes([h[10], h[11], h[12], h[13]]);
                let mut b = vec![0u8; len];
                s.read_exact(&mut b).ok()?;
                Some((kind, String::from_utf8(b).ok()?))
            };
            for _ in 0..5 {
                let Ok((mut s, _)) = listener.accept() else { break };
                let Some((kind, body)) = read_raw(&mut s) else { break };
                let reply = match kind {
                    GET_TREE => json!({"type": "root", "nodes": [{"type": "output", "rect": {"x": 0, "y": 0}, "nodes": [
                        {"type": "workspace", "name": "1", "nodes": [
                            {"type": "con", "id": 42, "pid": 777, "app_id": "kitty", "name": "term", "focused": true, "fullscreen_mode": 1, "rect": {"x": 0, "y": 0, "width": 1920, "height": 1080}}
                        ], "floating_nodes": []}
                    ]}]}),
                    GET_WORKSPACES => json!([{"id": 10, "num": 1, "name": "1", "output": "DP-1", "visible": true, "focused": true, "urgent": false}]),
                    GET_INPUTS => json!([{"type": "keyboard", "xkb_layout_names": ["English (US)", "Russian"], "xkb_active_layout_index": 1}]),
                    RUN_COMMAND => json!([{"success": body == "[con_id=42] focus"}]),
                    SUBSCRIBE => json!({"success": body.contains("workspace") && body.contains("window")}),
                    _ => json!({"success": true}),
                };
                let _ = put(&mut s, kind, &reply.to_string());
                if kind == SUBSCRIBE {
                    let _ = put(&mut s, 0x8000_0003, &json!({"change": "focus"}).to_string());
                }
            }
        });
        let req_at = |kind: u32, body: &str| {
            let mut s = UnixStream::connect(&sock).unwrap();
            put(&mut s, kind, body).unwrap();
            take(&mut s).unwrap().1
        };
        let tree = req_at(GET_TREE, "");
        let wss = req_at(GET_WORKSPACES, "");
        let (ws, wins) = model(&tree, &wss);
        assert_eq!(ws.len(), 1);
        assert_eq!(wins[0]["app_id"], "kitty");
        assert_eq!(wins[0]["is_fullscreen"], true);
        let inputs = req_at(GET_INPUTS, "");
        assert_eq!(inputs[0]["xkb_active_layout_index"], 1);
        assert_eq!(inputs[0]["xkb_layout_names"][1], "Russian");
        let r = req_at(RUN_COMMAND, "[con_id=42] focus");
        assert_eq!(r[0]["success"], true);
        let mut sub = UnixStream::connect(&sock).unwrap();
        put(&mut sub, SUBSCRIBE, r#"["workspace","window","input"]"#).unwrap();
        let (k1, v1) = take(&mut sub).unwrap();
        assert_eq!(k1, SUBSCRIBE);
        assert_eq!(v1["success"], true);
        let (k2, v2) = take(&mut sub).unwrap();
        assert_eq!(k2, 0x8000_0003);
        assert_eq!(v2["change"], "focus");
        let _ = srv.join();
        let _ = std::fs::remove_dir_all(&dir);
    }
}
