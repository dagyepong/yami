// D-Bus: сервер уведомлений (org.freedesktop.Notifications) и трей (StatusNotifierWatcher +
// хост, меню через com.canonical.dbusmenu). Всё в своей нити; в шелл уходят готовые данные.

use crate::app::Msg;
use crate::gfx::Img;
use crate::menu::{MAct, MItem};
use calloop::channel::Sender;
use std::collections::{HashMap, VecDeque};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Condvar, Mutex, OnceLock};
use zbus::blocking::{Connection, MessageIterator};
use zbus::zvariant::{OwnedValue, Value};

static CONN: OnceLock<Connection> = OnceLock::new();
static NOTIF_TX: OnceLock<Sender<Msg>> = OnceLock::new();
/// кто прислал уведомление (уникальное имя на шине): ответы, действия и закрытие уходят только
/// ему, а не всем на шине — набранный в уведомлении ответ не читает чужая программа
static SENDERS: Mutex<Vec<(u32, String)>> = Mutex::new(Vec::new());
/// потолки для текста от чужого процесса: история (до 500 карточек) не раздуется
const MAX_SUMMARY: usize = 512;
const MAX_BODY: usize = 8192;
const MAX_ACTIONS: usize = 8;

/// не длиннее max байт, по границе символа
fn cap(mut s: String, max: usize) -> String {
    if s.len() > max {
        let mut n = max;
        while !s.is_char_boundary(n) {
            n -= 1;
        }
        s.truncate(n);
        s.push('…');
    }
    s
}

/// начало строки не длиннее max байт (до разбора разметки: мегабайты тегов не перебираем)
fn head(s: &str, max: usize) -> &str {
    let mut n = s.len().min(max);
    while !s.is_char_boundary(n) {
        n -= 1;
    }
    &s[..n]
}

fn sender_of(id: u32) -> Option<String> {
    SENDERS.lock().ok()?.iter().find(|(i, _)| *i == id).map(|(_, s)| s.clone())
}

/// сигнал программе, приславшей уведомление id; уведомления самого шелла (тосты, скриншоты) — никому
fn emit_to<B: serde::Serialize + zbus::zvariant::DynamicType>(id: u32, name: &str, body: &B) {
    let (Some(c), Some(dst)) = (CONN.get(), sender_of(id)) else { return };
    let _ = c.emit_signal(Some(dst.as_str()), "/org/freedesktop/Notifications", "org.freedesktop.Notifications", name, body);
}

// ── уведомления ─────────────────────────────────────────────────────────────
pub struct Incoming {
    pub id: u32,
    pub app: String,
    pub icon: String,
    pub summary: String,
    pub body: String,
    pub actions: Vec<(String, String)>,
    pub urgency: u8,
    pub image: Option<Img>,
    pub timeout: i32,
}

struct NotifJob {
    id: u32,
    app: String,
    icon: String,
    summary: String,
    body: String,
    actions: Vec<(String, String)>,
    urgency: u8,
    timeout: i32,
    image_data: Option<OwnedValue>,
    image_paths: Vec<String>,
}

struct Notif {
    jobs: std::sync::mpsc::SyncSender<NotifJob>,
    next: Arc<AtomicU32>,
}

fn spawn_notif_worker(tx: Sender<Msg>) -> std::sync::mpsc::SyncSender<NotifJob> {
    let (jtx, jrx) = std::sync::mpsc::sync_channel::<NotifJob>(64);
    let _ = std::thread::Builder::new().name("notif-decode".into()).spawn(move || {
        for job in jrx {
            let mut image = job.image_data.as_deref().and_then(image_data);
            if image.is_none() {
                for p in &job.image_paths {
                    let path = crate::icons::uri_path(p).unwrap_or_else(|| std::path::PathBuf::from(p));
                    image = crate::icons::load_file(&path, 48);
                    if image.is_some() {
                        break;
                    }
                }
            }
            let _ = tx.send(Msg::Notif(Incoming {
                id: job.id,
                app: job.app,
                icon: job.icon,
                summary: job.summary,
                body: job.body,
                actions: job.actions,
                urgency: job.urgency,
                image,
                timeout: job.timeout,
            }));
        }
    });
    jtx
}

fn strip_markup(s: &str) -> String {
    let mut out = String::new();
    let mut tag = false;
    for c in s.chars() {
        match c {
            '<' => tag = true,
            '>' if tag => tag = false,
            _ if !tag => out.push(c),
            _ => {}
        }
    }
    // &amp; — последним: «&amp;lt;» — это текст «&lt;», а не «<»
    out.replace("&lt;", "<").replace("&gt;", ">").replace("&quot;", "\"").replace("&apos;", "'").replace("&#39;", "'").replace("&amp;", "&")
}

fn image_data(v: &Value) -> Option<Img> {
    let v = match v {
        Value::Value(b) => b.as_ref(),
        x => x,
    };
    let Value::Structure(s) = v else { return None };
    let f = s.fields();
    let num = |i: usize| -> i32 {
        match f.get(i) {
            Some(Value::I32(x)) => *x,
            _ => 0,
        }
    };
    let (w, h, stride) = (num(0) as i64, num(1) as i64, num(2) as i64);
    let alpha = matches!(f.get(3), Some(Value::Bool(true)));
    let ch = num(5) as i64;
    // размеры от чужого процесса: без переполнений, строка не короче пикселей, не больше 1024²
    // (иначе «картинка» 10⁵×10⁵ при stride 0 потребовала бы десятки гигабайт)
    if !(3..=4).contains(&ch) || !(1..=1024).contains(&w) || !(1..=1024).contains(&h) || stride < w * ch || stride > w * ch + 4096 {
        return None;
    }
    let need = (stride * (h - 1) + w * ch) as usize;
    let Some(Value::Array(a)) = f.get(6) else { return None };
    if a.len() < need || a.len() > 32 << 20 {
        return None;
    }
    let bytes: Vec<u8> = a.inner().iter().take(need).filter_map(|x| if let Value::U8(b) = x { Some(*b) } else { None }).collect();
    if bytes.len() < need {
        return None;
    }
    let mut img = image::RgbaImage::new(w as u32, h as u32);
    for y in 0..h {
        for x in 0..w {
            let o = (y * stride + x * ch) as usize;
            let a = if alpha && ch == 4 { bytes[o + 3] } else { 255 };
            img.put_pixel(x as u32, y as u32, image::Rgba([bytes[o], bytes[o + 1], bytes[o + 2], a]));
        }
    }
    Some(crate::icons::fit(img, 48))
}

#[zbus::interface(name = "org.freedesktop.Notifications")]
impl Notif {
    #[allow(clippy::too_many_arguments)]
    fn notify(&self, #[zbus(header)] hdr: zbus::message::Header<'_>, app_name: &str, replaces_id: u32, app_icon: &str, summary: &str, body: &str, actions: Vec<String>, hints: HashMap<String, OwnedValue>, expire_timeout: i32) -> u32 {
        let from = hdr.sender().map(|s| s.to_string()).unwrap_or_default();
        // заменить можно только своё уведомление: чужой номер (другой программы или шелла) — новое
        let mine = replaces_id > 0 && sender_of(replaces_id).is_some_and(|s| s == from);
        let id = if mine { replaces_id } else { self.next.fetch_add(1, Ordering::SeqCst) };
        if let Ok(mut v) = SENDERS.lock() {
            v.retain(|(i, _)| *i != id);
            v.push((id, from));
            // история не длиннее 500: старше — не нужны
            if v.len() > 600 {
                v.drain(..100);
            }
        }
        let urgency = match hints.get("urgency").map(|v| &**v) {
            Some(Value::U8(u)) => *u,
            _ => 1,
        };
        let mut image_data = None;
        for k in ["image-data", "image_data", "icon_data"] {
            if let Some(v) = hints.get(k).and_then(|v| v.try_clone().ok()) {
                image_data = Some(v);
                break;
            }
        }
        let mut image_paths = Vec::new();
        if image_data.is_none() {
            for k in ["image-path", "image_path"] {
                if let Some(Value::Str(p)) = hints.get(k).map(|v| &**v) {
                    image_paths.push(cap(p.as_str().to_string(), 1024));
                }
            }
        }
        let acts: Vec<(String, String)> = actions.chunks(2).filter(|c| c.len() == 2).take(MAX_ACTIONS).map(|c| (cap(c[0].clone(), 256), cap(c[1].clone(), 128))).collect();
        // декодирование картинки вынесено в отдельную нить, чтобы Notify не блокировал executor zbus
        let _ = self.jobs.try_send(NotifJob {
            id,
            app: cap(app_name.to_string(), 128),
            icon: cap(app_icon.trim_start_matches("file://").to_string(), 1024),
            summary: cap(strip_markup(head(summary, MAX_SUMMARY * 4)), MAX_SUMMARY),
            body: cap(strip_markup(head(body, MAX_BODY * 4)), MAX_BODY),
            actions: acts,
            urgency,
            timeout: expire_timeout,
            image_data,
            image_paths,
        });
        id
    }
    /// закрыть можно только своё уведомление
    fn close_notification(&self, #[zbus(header)] hdr: zbus::message::Header<'_>, id: u32) {
        if hdr.sender().is_some_and(|s| sender_of(id).is_some_and(|o| o == s.as_str())) {
            if let Some(tx) = NOTIF_TX.get() {
                let _ = tx.send(Msg::NotifClose(id));
            }
        }
    }
    fn get_capabilities(&self) -> Vec<String> {
        ["actions", "body", "body-markup", "icon-static", "persistence", "inline-reply"].iter().map(|s| s.to_string()).collect()
    }
    fn get_server_information(&self) -> (String, String, String, String) {
        ("yami-shell".into(), "YAMI".into(), env!("CARGO_PKG_VERSION").into(), "1.2".into())
    }
}

/// уведомление закрыто (reason: 1 истекло, 2 закрыл человек, 3 закрыли через D-Bus)
pub fn notif_closed(id: u32, reason: u32) {
    emit_to(id, "NotificationClosed", &(id, reason));
    // истекло — карточка ушла в историю, её действия ещё нажимают; закрыта — забыть отправителя
    if reason != 1 {
        if let Ok(mut v) = SENDERS.lock() {
            v.retain(|(i, _)| *i != id);
        }
    }
}
/// ответ из окна ответа (inline-reply)
pub fn notif_replied(id: u32, text: &str) {
    emit_to(id, "NotificationReplied", &(id, text));
}
pub fn notif_action(id: u32, key: &str) {
    emit_to(id, "ActionInvoked", &(id, key));
}

// ── трей ────────────────────────────────────────────────────────────────────
pub struct TrayItem {
    pub service: String,
    pub bus: String,
    pub path: String,
    /// Id программы (nm-applet, steam…) и подпись для людей
    pub id: String,
    pub title: String,
    pub status: String,
    pub icon: String,
    /// файл значка программы: IconName путём или из её IconThemePath (найден в нити D-Bus)
    pub file: Option<String>,
    pub pixmap: Option<std::rc::Rc<Img>>,
    pub menu: String,
    pub is_menu: bool,
}

impl TrayItem {
    /// апплет сети (nm-applet и подобные): когда в баре есть модуль `net`, в трее он второй
    /// значок сети (#16)
    pub fn net_applet(&self) -> bool {
        const IDS: &[&str] = &["nm-applet", "nm-tray", "network-manager-applet", "iwgtk", "connman-gtk", "cmst"];
        IDS.contains(&self.id.to_ascii_lowercase().as_str()) || self.icon.starts_with("nm-")
    }
}

pub struct TrayUpsert {
    pub service: String,
    pub bus: String,
    pub path: String,
    pub id: String,
    pub title: String,
    pub status: String,
    pub icon: String,
    pub file: Option<String>,
    pub pixmap: Option<Img>,
    pub menu: String,
    pub is_menu: bool,
}

pub enum TrayEv {
    Upsert(Box<TrayUpsert>),
    Remove(String),
}

pub fn apply(list: &mut Vec<TrayItem>, e: TrayEv) {
    match e {
        TrayEv::Remove(s) => list.retain(|i| i.service != s),
        TrayEv::Upsert(u) => {
            let TrayUpsert { service, bus, path, id, title, status, icon, file, pixmap, menu, is_menu } = *u;
            let it = TrayItem { service: service.clone(), bus, path, id, title, status, icon, file, pixmap: pixmap.map(std::rc::Rc::new), menu, is_menu };
            if let Some(x) = list.iter_mut().find(|i| i.service == service) {
                *x = it;
            } else {
                list.push(it);
            }
        }
    }
}

/// зарегистрированный значок: key = «шина+путь» (так его зовут хосты), owner — уникальное имя
/// процесса. Сигналы значка (NewIcon, NewStatus…) приходят от уникального имени, а регистрируются
/// программы часто общеизвестным (org.kde.StatusNotifierItem-PID-N): без owner их смена значка
/// терялась, а у чужого наблюдателя — давала второй, дублирующий значок
#[derive(Clone)]
struct Reg {
    bus: String,
    path: String,
    owner: String,
}

impl Reg {
    /// ключ значка и в баре, и в RegisteredStatusNotifierItems: шина и путь
    fn key(&self) -> String {
        format!("{}{}", self.bus, self.path)
    }
}

type Regs = Arc<Mutex<Vec<Reg>>>;

/// добавить или обновить запись; false — потолок (64), значок не берём
fn reg_put(regs: &Regs, r: Reg) -> bool {
    let mut it = regs.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(x) = it.iter_mut().find(|x| x.bus == r.bus && x.path == r.path) {
        *x = r;
        return true;
    }
    // потолок: процесс, регистрирующий значки в цикле, не забьёт бар и память
    if it.len() >= 64 {
        return false;
    }
    it.push(r);
    true
}

type RefreshInner = (Mutex<VecDeque<(String, String)>>, Condvar);

/// дедуплицированная очередь обновлений трея (потолок 64): регистрации и сигналы не блокируют
/// нить D-Bus и не дёргают refresh_item по несколько раз на пачку сигналов одного значка
#[derive(Clone)]
struct RefreshQueue(Arc<RefreshInner>);

impl RefreshQueue {
    fn new() -> Self {
        Self(Arc::new((Mutex::new(VecDeque::new()), Condvar::new())))
    }
    fn push(&self, bus: String, path: String) {
        let (mu, cv) = &*self.0;
        let mut q = mu.lock().unwrap_or_else(|e| e.into_inner());
        if q.len() < 64 && !q.iter().any(|(b, p)| b == &bus && p == &path) {
            q.push_back((bus, path));
            cv.notify_one();
        }
    }
    fn pop(&self) -> (String, String) {
        let (mu, cv) = &*self.0;
        let mut q = mu.lock().unwrap_or_else(|e| e.into_inner());
        loop {
            if let Some(v) = q.pop_front() {
                return v;
            }
            q = cv.wait(q).unwrap_or_else(|e| e.into_inner());
        }
    }
}

/// значок, о котором сказал чужой наблюдатель: записать и поставить в очередь обновления
fn adopt(c: &Connection, items: &Regs, refresh: &RefreshQueue, service: &str) {
    let (b, pa) = split_service(service);
    if reg_put(items, Reg { owner: name_owner(c, &b), bus: b.clone(), path: pa.clone() }) {
        refresh.push(b, pa);
    }
}

/// уникальное имя владельца шины (у уникального имени — оно само)
fn name_owner(c: &Connection, bus: &str) -> String {
    if bus.starts_with(':') {
        return bus.to_string();
    }
    c.call_method(Some("org.freedesktop.DBus"), "/org/freedesktop/DBus", Some("org.freedesktop.DBus"), "GetNameOwner", &(bus,))
        .ok()
        .and_then(|m| m.body().deserialize::<String>().ok())
        .unwrap_or_default()
}

/// то же асинхронно — для вызова внутри #[zbus::interface]: синхронный block_on на потоке
/// executor-а zbus намертво блокирует чтение ответа из сокета (вешает весь трей и уведомления)
async fn name_owner_async(c: &zbus::Connection, bus: &str) -> String {
    if bus.starts_with(':') {
        return bus.to_string();
    }
    c.call_method(Some("org.freedesktop.DBus"), "/org/freedesktop/DBus", Some("org.freedesktop.DBus"), "GetNameOwner", &(bus,))
        .await
        .ok()
        .and_then(|m| m.body().deserialize::<String>().ok())
        .unwrap_or_default()
}

struct Watcher {
    items: Regs,
    refresh: RefreshQueue,
}

#[zbus::interface(name = "org.kde.StatusNotifierWatcher")]
impl Watcher {
    async fn register_status_notifier_item(&self, service: &str, #[zbus(header)] hdr: zbus::message::Header<'_>, #[zbus(connection)] conn: &zbus::Connection) {
        let sender = hdr.sender().map(|s| s.to_string()).unwrap_or_default();
        if sender.is_empty() {
            return;
        }
        let (bus, path) = if service.starts_with('/') {
            (sender.clone(), service.to_string())
        } else {
            let (b, pa) = split_service(service);
            // чужой клиент не может захватить well-known или уникальное имя другого приложения
            let ok = if b.starts_with(':') { b == sender } else { name_owner_async(conn, &b).await == sender };
            if !ok {
                return;
            }
            (b, pa)
        };
        let key = format!("{bus}{path}");
        if !reg_put(&self.items, Reg { bus: bus.clone(), path: path.clone(), owner: sender }) {
            return;
        }
        let _ = conn.emit_signal(None::<&str>, "/StatusNotifierWatcher", "org.kde.StatusNotifierWatcher", "StatusNotifierItemRegistered", &(key.as_str(),)).await;
        self.refresh.push(bus, path);
    }
    async fn register_status_notifier_host(&self, _service: &str, #[zbus(connection)] conn: &zbus::Connection) {
        let _ = conn.emit_signal(None::<&str>, "/StatusNotifierWatcher", "org.kde.StatusNotifierWatcher", "StatusNotifierHostRegistered", &()).await;
    }
    #[zbus(property)]
    fn registered_status_notifier_items(&self) -> Vec<String> {
        self.items.lock().unwrap_or_else(|e| e.into_inner()).iter().map(Reg::key).collect()
    }
    #[zbus(property)]
    fn is_status_notifier_host_registered(&self) -> bool {
        true
    }
    #[zbus(property)]
    fn protocol_version(&self) -> i32 {
        0
    }
}

fn split_service(s: &str) -> (String, String) {
    match s.find('/') {
        Some(i) => (s[..i].to_string(), s[i..].to_string()),
        None => (s.to_string(), "/StatusNotifierItem".to_string()),
    }
}

fn unwrap_val<'a>(mut v: &'a Value<'a>) -> &'a Value<'a> {
    while let Value::Value(inner) = v {
        v = inner.as_ref();
    }
    v
}

fn pixmap(v: Option<OwnedValue>) -> Option<Img> {
    let v = v?;
    let Value::Array(a) = unwrap_val(&v) else { return None };
    // берём картинку ближе всего к 16 (но не меньше, если есть); размеры проверяем до аллокации
    let mut best: Option<(i32, i32, &zbus::zvariant::Array<'_>)> = None;
    for e in a.inner() {
        let Value::Structure(s) = e else { continue };
        let f = s.fields();
        let (Some(Value::I32(w)), Some(Value::I32(h)), Some(Value::Array(d))) = (f.first(), f.get(1), f.get(2)) else { continue };
        if !(1..=1024).contains(w) || !(1..=1024).contains(h) {
            continue;
        }
        let need = (*w as usize) * (*h as usize) * 4;
        if d.len() < need || d.len() > 16 << 20 {
            continue;
        }
        let better = match &best {
            None => true,
            Some((bw, _, _)) => (*bw < 16 && *w > *bw) || (*w >= 16 && *w < *bw),
        };
        if better {
            best = Some((*w, *h, d));
        }
    }
    let (w, h, arr) = best?;
    let need = (w as usize) * (h as usize) * 4;
    let d: Vec<u8> = arr.inner().iter().take(need).filter_map(|x| if let Value::U8(b) = x { Some(*b) } else { None }).collect();
    if d.len() < need {
        return None;
    }
    let mut img = image::RgbaImage::new(w as u32, h as u32);
    for (i, px) in d.as_chunks::<4>().0.iter().take((w * h) as usize).enumerate() {
        // ARGB32 в сетевом порядке
        img.put_pixel(i as u32 % w as u32, i as u32 / w as u32, image::Rgba([px[1], px[2], px[3], px[0]]));
    }
    Some(crate::icons::fit(img, 16))
}

fn sni_get(c: &Connection, bus: &str, path: &str, prop: &str) -> Option<OwnedValue> {
    c.call_method(Some(bus), path, Some("org.freedesktop.DBus.Properties"), "Get", &("org.kde.StatusNotifierItem", prop))
        .ok()
        .and_then(|m| m.body().deserialize::<OwnedValue>().ok())
}

fn val_str(v: Option<&OwnedValue>) -> String {
    match v.map(|x| unwrap_val(x)) {
        Some(Value::Str(s)) => s.to_string(),
        Some(Value::ObjectPath(p)) => p.to_string(),
        _ => String::new(),
    }
}

fn val_bool(v: Option<&OwnedValue>) -> bool {
    matches!(v.map(|x| unwrap_val(x)), Some(Value::Bool(true)))
}

fn refresh_item(c: &Connection, items: &Regs, bus: &str, path: &str, tx: &Sender<Msg>) {
    // один GetAll вместо десятка Get и без Proxy::new (который подписывается на PropertiesChanged)
    let mut props: Option<HashMap<String, OwnedValue>> = match c.call_method(Some(bus), path, Some("org.freedesktop.DBus.Properties"), "GetAll", &("org.kde.StatusNotifierItem",)) {
        Ok(m) => m.body().deserialize::<HashMap<String, OwnedValue>>().ok(),
        Err(zbus::Error::MethodError(name, _, _))
            if matches!(
                name.as_str(),
                "org.freedesktop.DBus.Error.ServiceUnknown"
                    | "org.freedesktop.DBus.Error.NameHasNoOwner"
                    | "org.freedesktop.DBus.Error.UnknownObject"
                    | "org.freedesktop.DBus.Error.NoReply"
                    | "org.freedesktop.DBus.Error.Timeout"
            ) =>
        {
            return;
        }
        Err(zbus::Error::MethodError(_, _, _)) => None,
        Err(_) => return,
    };
    let mut get = |k: &str| -> Option<OwnedValue> {
        match props.as_mut() {
            Some(map) => map.remove(k),
            None => sni_get(c, bus, path, k),
        }
    };
    let s = |v: Option<OwnedValue>| val_str(v.as_ref());
    let menu = s(get("Menu"));
    let status = s(get("Status"));
    // программа зовёт: свой значок «внимания», если он есть (Discord — непрочитанные)
    let att = status == "NeedsAttention";
    let mut icon = if att { s(get("AttentionIconName")) } else { String::new() };
    let mut pm = if att && icon.is_empty() { pixmap(get("AttentionIconPixmap")) } else { None };
    if icon.is_empty() && pm.is_none() {
        icon = s(get("IconName"));
    }
    // файл из папки программы рисуется первым; без него — картинка: имени может не быть в теме
    // значков (Steam, Electron). Картинку разбираем, только если файла нет
    let file = icon_file(&icon, &s(get("IconThemePath")));
    if pm.is_none() && file.is_none() {
        pm = pixmap(get("IconPixmap"));
    }
    let id = s(get("Id"));
    let title = {
        let t = s(get("Title"));
        if t.is_empty() { id.clone() } else { t }
    };
    let is_menu = val_bool(get("ItemIsMenu").as_ref());
    // гонка Remove/Upsert: если клиент уже ушёл, пока шёл GetAll, не шлём призрачный значок
    let alive = items.lock().unwrap_or_else(|e| e.into_inner()).iter().any(|r| r.bus == bus && r.path == path);
    if !alive {
        return;
    }
    let _ = tx.send(Msg::Tray(TrayEv::Upsert(Box::new(TrayUpsert {
        service: format!("{bus}{path}"),
        bus: bus.into(),
        path: path.into(),
        id,
        title,
        status,
        icon,
        file,
        pixmap: pm,
        menu,
        is_menu,
    }))));
}

/// файл значка трея: IconName — путь к файлу, или имя в IconThemePath программы (прямо в
/// папке или в её теме: hicolor/22x22/apps/…). Из размеров — ближайший сверху к 16, потом svg
fn icon_file(name: &str, dir: &str) -> Option<String> {
    let ok = |p: &std::path::Path| std::fs::metadata(p).map(|m| m.is_file()).unwrap_or(false);
    if name.starts_with('/') {
        return ok(std::path::Path::new(name)).then(|| name.to_string());
    }
    if name.is_empty() || dir.is_empty() || name.contains('/') {
        return None;
    }
    let (mut best, mut seen): (Option<(i32, std::path::PathBuf)>, usize) = (None, 0);
    let mut stack = vec![(std::path::PathBuf::from(dir), 0)];
    'walk: while let Some((d, depth)) = stack.pop() {
        let Ok(rd) = std::fs::read_dir(&d) else { continue };
        for e in rd.flatten() {
            // чужая папка: глубина и число записей ограничены
            seen += 1;
            if seen > 4000 {
                break 'walk;
            }
            let p = e.path();
            if e.file_type().map(|t| t.is_dir()).unwrap_or(false) {
                if depth < 4 {
                    stack.push((p, depth + 1));
                }
                continue;
            }
            let (Some(stem), Some(ext)) = (p.file_stem().and_then(|x| x.to_str()), p.extension().and_then(|x| x.to_str())) else { continue };
            if stem != name || !matches!(ext, "png" | "svg") {
                continue;
            }
            // размер из пути: …/22x22/… ; без него — как средний
            let n = p.iter().find_map(|c| c.to_str()?.split_once('x')?.0.parse::<i32>().ok());
            let score = match (ext, n) {
                ("svg", _) => 70,
                (_, Some(n)) if n >= 16 => n,
                (_, Some(n)) => 1000 - n,
                _ => 80,
            };
            if best.as_ref().map(|b| score < b.0).unwrap_or(true) {
                best = Some((score, p));
            }
        }
    }
    best.and_then(|b| b.1.to_str().map(String::from))
}

/// ЛКМ / СКМ / колесо по значку трея
pub fn tray_call(bus: &str, path: &str, method: &'static str, x: i32, y: i32) {
    let (bus, path) = (bus.to_string(), path.to_string());
    std::thread::spawn(move || {
        let Some(c) = CONN.get() else { return };
        let _ = match method {
            "Scroll" => c.call_method(Some(bus.as_str()), path.as_str(), Some("org.kde.StatusNotifierItem"), "Scroll", &(x, "vertical")),
            m => c.call_method(Some(bus.as_str()), path.as_str(), Some("org.kde.StatusNotifierItem"), m, &(x, y)),
        };
    });
}

fn menu_item(v: &Value, svc: &str, mpath: &str, depth: usize, budget: &mut usize) -> Option<MItem> {
    if depth > 8 || *budget == 0 {
        return None;
    }
    *budget -= 1;
    let v = match v {
        Value::Value(b) => b.as_ref(),
        x => x,
    };
    let Value::Structure(s) = v else { return None };
    let f = s.fields();
    let Some(Value::I32(id)) = f.first() else { return None };
    let mut props: HashMap<String, Value> = HashMap::new();
    if let Some(Value::Dict(d)) = f.get(1) {
        for (k, val) in d.iter() {
            if let Value::Str(k) = k {
                let val = match val {
                    Value::Value(b) => b.as_ref().try_clone().ok()?,
                    x => x.try_clone().ok()?,
                };
                props.insert(k.to_string(), val);
            }
        }
    }
    let st = |k: &str| match props.get(k) {
        Some(Value::Str(s)) => s.to_string(),
        _ => String::new(),
    };
    let bl = |k: &str, d: bool| match props.get(k) {
        Some(Value::Bool(b)) => *b,
        _ => d,
    };
    if !bl("visible", true) {
        return None;
    }
    if st("type") == "separator" {
        return Some(MItem::sep());
    }
    let mut children = vec![];
    if let Some(Value::Array(a)) = f.get(2) {
        for c in a.inner() {
            if *budget == 0 {
                break;
            }
            if let Some(m) = menu_item(c, svc, mpath, depth + 1, budget) {
                children.push(m);
            }
        }
    }
    let check = if st("toggle-type").is_empty() {
        None
    } else {
        Some(matches!(props.get("toggle-state"), Some(Value::I32(1))))
    };
    // «_Файл» → «Файл»
    let label = st("label").replace("__", "\u{1}").replace('_', "").replace('\u{1}', "_");
    Some(MItem {
        label,
        icon: st("icon-name"),
        check,
        enabled: bl("enabled", true),
        sep: false,
        danger: false,
        act: Some(MAct::Tray(svc.to_string(), mpath.to_string(), *id)),
        children,
    })
}

/// ПКМ по значку: dbusmenu → пиксельное меню
pub fn tray_menu(service: &str, bus: &str, menu: &str, tx: Sender<Msg>) {
    let (svc, bus, menu) = (service.to_string(), bus.to_string(), menu.to_string());
    std::thread::spawn(move || {
        let Some(c) = CONN.get() else { return };
        let _ = c.call_method(Some(bus.as_str()), menu.as_str(), Some("com.canonical.dbusmenu"), "AboutToShow", &(0i32,));
        let Ok(m) = c.call_method(Some(bus.as_str()), menu.as_str(), Some("com.canonical.dbusmenu"), "GetLayout", &(0i32, -1i32, Vec::<String>::new())) else { return };
        type LayoutReply = (u32, (i32, HashMap<String, OwnedValue>, Vec<OwnedValue>));
        let Ok((_rev, (_, _, kids))): Result<LayoutReply, _> = m.body().deserialize() else { return };
        let key = format!("{bus}|{menu}");
        let mut budget = 256usize;
        let items: Vec<MItem> = kids.iter().filter_map(|k| menu_item(k, &key, &menu, 0, &mut budget)).collect();
        let _ = tx.send(Msg::TrayMenu(svc, items));
    });
}

pub fn tray_menu_click(svc: &str, path: &str, id: i32) {
    let bus = svc.split('|').next().unwrap_or("").to_string();
    let path = path.to_string();
    std::thread::spawn(move || {
        let Some(c) = CONN.get() else { return };
        let ts = 0u32;
        let _ = c.call_method(Some(bus.as_str()), path.as_str(), Some("com.canonical.dbusmenu"), "Event", &(id, "clicked", Value::from(0i32), ts));
    });
}

/// notif, tray: шелл — сервер уведомлений и хозяин трея (настройки → службы); выключенное
/// отдаётся другим (mako, dunst, waybar)
pub fn spawn(tx: Sender<Msg>, notif: bool, tray: bool) {
    std::thread::Builder::new()
        .name("dbus".into())
        .spawn(move || {
            let Ok(c) = Connection::session() else {
                eprintln!("{}", crate::tf!("dbus: нет сессионной шины", "dbus: no session bus", "dbus: sem barramento de sessão"));
                return;
            };
            let _ = CONN.set(c.clone());
            let _ = NOTIF_TX.set(tx.clone());
            use zbus::fdo::RequestNameFlags;
            if notif {
                let next = Arc::new(AtomicU32::new(1));
                let jobs = spawn_notif_worker(tx.clone());
                let _ = c.object_server().at("/org/freedesktop/Notifications", Notif { jobs, next });
                let flags = RequestNameFlags::ReplaceExisting | RequestNameFlags::AllowReplacement;
                if let Err(e) = c.request_name_with_flags("org.freedesktop.Notifications", flags) {
                    eprintln!("{}", crate::tf!("dbus: уведомления заняты другим сервером: {e}", "dbus: notifications are owned by another server: {e}", "dbus: outro servidor controla as notificações: {e}"));
                }
            }
            if !tray {
                // соединение живёт в CONN: меню трея и сигналы уведомлений ходят через него
                return;
            }
            // трей: свой наблюдатель, а если он уже есть — подключаемся к нему хостом
            let items: Regs = Arc::new(Mutex::new(Vec::new()));
            let refresh = RefreshQueue::new();
            // отдельное соединение с жёстким таймаутом 2 с: подвисший SNI не блокирует остальные значки
            let rc = zbus::blocking::connection::Builder::session()
                .ok()
                .and_then(|b| b.method_timeout(std::time::Duration::from_secs(2)).build().ok())
                .unwrap_or_else(|| c.clone());
            let r_q = refresh.clone();
            let r_items = items.clone();
            let r_tx = tx.clone();
            let _ = std::thread::Builder::new().name("tray-refresh".into()).spawn(move || loop {
                let (bus, path) = r_q.pop();
                refresh_item(&rc, &r_items, &bus, &path, &r_tx);
            });
            let _ = c.object_server().at("/StatusNotifierWatcher", Watcher { items: items.clone(), refresh: refresh.clone() });
            let mut own = c.request_name_with_flags("org.kde.StatusNotifierWatcher", RequestNameFlags::DoNotQueue.into()).is_ok();
            let mut watcher_owner = if own { String::new() } else { name_owner(&c, "org.kde.StatusNotifierWatcher") };
            let host = format!("org.kde.StatusNotifierHost-{}", std::process::id());
            let _ = c.request_name(host.as_str());
            if !own {
                let _ = c.call_method(Some("org.kde.StatusNotifierWatcher"), "/StatusNotifierWatcher", Some("org.kde.StatusNotifierWatcher"), "RegisterStatusNotifierHost", &(host.as_str(),));
                if let Ok(m) = c.call_method(Some("org.kde.StatusNotifierWatcher"), "/StatusNotifierWatcher", Some("org.freedesktop.DBus.Properties"), "Get", &("org.kde.StatusNotifierWatcher", "RegisteredStatusNotifierItems")) {
                    if let Ok(v) = m.body().deserialize::<OwnedValue>() {
                        if let Value::Array(a) = unwrap_val(&v) {
                            for e in a.inner() {
                                if let Value::Str(s) = e {
                                    adopt(&c, &items, &refresh, s.as_str());
                                }
                            }
                        }
                    }
                }
            }
            // подписываемся только на нужные интерфейсы (а не на все сигналы шины — меньше пробуждений)
            let rules = [
                zbus::MatchRule::builder().msg_type(zbus::message::Type::Signal).sender("org.freedesktop.DBus").and_then(|b| b.interface("org.freedesktop.DBus")).and_then(|b| b.member("NameOwnerChanged")).map(|b| b.build()),
                zbus::MatchRule::builder().msg_type(zbus::message::Type::Signal).interface("org.kde.StatusNotifierItem").map(|b| b.build()),
                zbus::MatchRule::builder().msg_type(zbus::message::Type::Signal).interface("org.kde.StatusNotifierWatcher").map(|b| b.build()),
            ];
            if let Ok(dbus_proxy) = zbus::blocking::fdo::DBusProxy::new(&c) {
                for r in rules.into_iter().flatten() {
                    let _ = dbus_proxy.add_match_rule(r);
                }
            }
            let it = MessageIterator::from(&c);
            for m in it {
                let Ok(m) = m else { continue };
                if m.header().message_type() != zbus::message::Type::Signal {
                    continue;
                }
                let h = m.header();
                let iface = h.interface().map(|i| i.to_string()).unwrap_or_default();
                let member = h.member().map(|i| i.to_string()).unwrap_or_default();
                let sender = h.sender().map(|s| s.to_string()).unwrap_or_default();
                let path = h.path().map(|p| p.to_string()).unwrap_or_default();
                match (iface.as_str(), member.as_str()) {
                    // подсказку трей не показывает: NewToolTip (часто, у анимированных) — мимо
                    ("org.kde.StatusNotifierItem", sig) if sig != "NewToolTip" => {
                        // значок ищем по уникальному имени отправителя и пути, обновляем в фоновой нити
                        let r = items.lock().unwrap_or_else(|e| e.into_inner()).iter().find(|r| r.owner == sender && r.path == path).cloned();
                        if let Some(r) = r {
                            refresh.push(r.bus, r.path);
                        }
                    }
                    ("org.kde.StatusNotifierWatcher", "StatusNotifierItemRegistered") if !own && !watcher_owner.is_empty() && sender == watcher_owner => {
                        if let Ok(s) = m.body().deserialize::<String>() {
                            adopt(&c, &items, &refresh, &s);
                        }
                    }
                    ("org.kde.StatusNotifierWatcher", "StatusNotifierItemUnregistered") if !own && !watcher_owner.is_empty() && sender == watcher_owner => {
                        if let Ok(s) = m.body().deserialize::<String>() {
                            let (b, pa) = split_service(&s);
                            let key = format!("{b}{pa}");
                            items.lock().unwrap_or_else(|e| e.into_inner()).retain(|r| r.key() != key);
                            let _ = tx.send(Msg::Tray(TrayEv::Remove(key)));
                        }
                    }
                    ("org.freedesktop.DBus", "NameOwnerChanged") if sender == "org.freedesktop.DBus" => {
                        if let Ok((name, _old, new)) = m.body().deserialize::<(String, String, String)>() {
                            if name == "org.kde.StatusNotifierWatcher" {
                                watcher_owner = new.clone();
                            }
                            if new.is_empty() {
                                // чужой наблюдатель ушёл — подхватываем роль хозяина трея сами
                                if !own && name == "org.kde.StatusNotifierWatcher" {
                                    own = c.request_name_with_flags("org.kde.StatusNotifierWatcher", RequestNameFlags::DoNotQueue.into()).is_ok();
                                    if own {
                                        watcher_owner.clear();
                                    }
                                }
                                // ушёл процесс (уникальное имя) или его общеизвестное имя
                                let gone: Vec<String> = {
                                    let mut it = items.lock().unwrap_or_else(|e| e.into_inner());
                                    let g: Vec<String> = it.iter().filter(|r| r.owner == name || r.bus == name).map(Reg::key).collect();
                                    it.retain(|r| !g.contains(&r.key()));
                                    g
                                };
                                for k in gone {
                                    if own {
                                        let _ = c.emit_signal(None::<&str>, "/StatusNotifierWatcher", "org.kde.StatusNotifierWatcher", "StatusNotifierItemUnregistered", &(k.as_str(),));
                                    }
                                    let _ = tx.send(Msg::Tray(TrayEv::Remove(k)));
                                }
                            } else {
                                // смена владельца well-known имени: обновляем owner, чтобы сигналы не терялись
                                let mut it = items.lock().unwrap_or_else(|e| e.into_inner());
                                for r in it.iter_mut() {
                                    if r.bus == name {
                                        r.owner = new.clone();
                                    }
                                }
                            }
                        }
                    }
                    _ => {}
                }
            }
        })
        .ok();
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{BufRead, BufReader};
    use std::process::{Child, Command, Stdio};
    use std::time::Duration;

    struct BusGuard(Child);
    impl Drop for BusGuard {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }

    struct FakeItem;
    #[zbus::interface(name = "org.kde.StatusNotifierItem")]
    impl FakeItem {
        #[zbus(property)]
        fn id(&self) -> String {
            "discord".into()
        }
        #[zbus(property)]
        fn title(&self) -> String {
            "Discord".into()
        }
        #[zbus(property)]
        fn status(&self) -> String {
            "Active".into()
        }
        #[zbus(property)]
        fn icon_name(&self) -> String {
            "discord".into()
        }
        #[zbus(property)]
        fn icon_theme_path(&self) -> String {
            String::new()
        }
        #[zbus(property)]
        fn menu(&self) -> zbus::zvariant::OwnedObjectPath {
            zbus::zvariant::OwnedObjectPath::try_from("/Menu").unwrap()
        }
        #[zbus(property)]
        fn item_is_menu(&self) -> bool {
            false
        }
    }

    #[test]
    fn refresh_queue_dedups_and_caps() {
        let q = RefreshQueue::new();
        q.push(":1.1".into(), "/a".into());
        q.push(":1.1".into(), "/a".into());
        q.push(":1.2".into(), "/b".into());
        assert_eq!(q.pop(), (":1.1".into(), "/a".into()));
        assert_eq!(q.pop(), (":1.2".into(), "/b".into()));
        for i in 0..80 {
            q.push(format!(":1.{i}"), "/p".into());
        }
        assert_eq!(q.0.0.lock().unwrap().len(), 64);
    }

    #[test]
    fn watcher_well_known_no_deadlock_and_rejects_spoof() {
        let Ok(mut ch) = Command::new("dbus-daemon")
            .args(["--session", "--nofork", "--print-address=1"])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
        else {
            return;
        };
        let mut addr = String::new();
        if let Some(out) = ch.stdout.take() {
            let _ = BufReader::new(out).read_line(&mut addr);
        }
        let _guard = BusGuard(ch);
        let addr = addr.trim().to_string();
        if addr.is_empty() {
            return;
        }

        // поднимаем серверную часть (Watcher + Notif) на изолированной шине
        let srv = zbus::blocking::connection::Builder::address(addr.as_str()).unwrap().build().unwrap();
        let (tx, rx) = calloop::channel::channel::<Msg>();
        let items: Regs = Arc::new(Mutex::new(Vec::new()));
        let refresh = RefreshQueue::new();
        let jobs = spawn_notif_worker(tx.clone());
        srv.object_server().at("/org/freedesktop/Notifications", Notif { jobs, next: Arc::new(AtomicU32::new(1)) }).unwrap();
        srv.object_server().at("/StatusNotifierWatcher", Watcher { items: items.clone(), refresh: refresh.clone() }).unwrap();
        srv.request_name("org.freedesktop.Notifications").unwrap();
        srv.request_name("org.kde.StatusNotifierWatcher").unwrap();

        // клиент 1: well-known имя как у Discord/Electron/Qt — раньше здесь вешался весь executor zbus
        let c1 = zbus::blocking::connection::Builder::address(addr.as_str()).unwrap().build().unwrap();
        c1.object_server().at("/StatusNotifierItem", FakeItem).unwrap();
        c1.request_name("org.kde.StatusNotifierItem-4242-1").unwrap();
        let c1_uniq = c1.unique_name().unwrap().to_string();

        // проверяем в отдельной нити с жёстким таймаутом: при дедлоке тест упадёт, а не повиснет
        let (done_tx, done_rx) = std::sync::mpsc::channel();
        let addr2 = addr.clone();
        let c1_call = c1.clone();
        std::thread::spawn(move || {
            c1_call
                .call_method(
                    Some("org.kde.StatusNotifierWatcher"),
                    "/StatusNotifierWatcher",
                    Some("org.kde.StatusNotifierWatcher"),
                    "RegisterStatusNotifierItem",
                    &("org.kde.StatusNotifierItem-4242-1",),
                )
                .unwrap();
            // уведомления на том же соединении тоже должны отвечать
            let m = c1_call
                .call_method(
                    Some("org.freedesktop.Notifications"),
                    "/org/freedesktop/Notifications",
                    Some("org.freedesktop.Notifications"),
                    "GetServerInformation",
                    &(),
                )
                .unwrap();
            let info: (String, String, String, String) = m.body().deserialize().unwrap();
            assert_eq!(info.0, "yami-shell");

            // клиент 2 пытается перехватить чужое well-known и чужое уникальное имя
            let c2 = zbus::blocking::connection::Builder::address(addr2.as_str()).unwrap().build().unwrap();
            c2.call_method(
                Some("org.kde.StatusNotifierWatcher"),
                "/StatusNotifierWatcher",
                Some("org.kde.StatusNotifierWatcher"),
                "RegisterStatusNotifierItem",
                &("org.kde.StatusNotifierItem-4242-1",),
            )
            .unwrap();
            c2.call_method(
                Some("org.kde.StatusNotifierWatcher"),
                "/StatusNotifierWatcher",
                Some("org.kde.StatusNotifierWatcher"),
                "RegisterStatusNotifierItem",
                &(c1_uniq.as_str(),),
            )
            .unwrap();
            // свой путь клиента 2 должен приняться
            c2.call_method(
                Some("org.kde.StatusNotifierWatcher"),
                "/StatusNotifierWatcher",
                Some("org.kde.StatusNotifierWatcher"),
                "RegisterStatusNotifierItem",
                &("/org/ayatana/NotificationItem/app2",),
            )
            .unwrap();
            let _ = done_tx.send((c1_uniq, c2.unique_name().unwrap().to_string()));
        });

        let (u1, u2) = done_rx.recv_timeout(Duration::from_secs(5)).expect("StatusNotifierWatcher deadlocked on well-known name");
        let list = items.lock().unwrap().clone();
        assert_eq!(list.len(), 2);
        assert_eq!(list[0].bus, "org.kde.StatusNotifierItem-4242-1");
        assert_eq!(list[0].path, "/StatusNotifierItem");
        assert_eq!(list[0].owner, u1);
        assert_eq!(list[1].bus, u2);
        assert_eq!(list[1].path, "/org/ayatana/NotificationItem/app2");
        assert_eq!(list[1].owner, u2);

        // refresh_item через GetAll достаёт все свойства FakeItem за один вызов
        let (bus, path) = refresh.pop();
        refresh_item(&srv, &items, &bus, &path, &tx);
        match rx.try_recv() {
            Ok(Msg::Tray(TrayEv::Upsert(u))) => {
                assert_eq!(u.id, "discord");
                assert_eq!(u.title, "Discord");
                assert_eq!(u.status, "Active");
                assert_eq!(u.icon, "discord");
                assert_eq!(u.menu, "/Menu");
            }
            _ => panic!("expected TrayEv::Upsert from refresh_item"),
        }
        // после ухода процесса refresh_item не шлёт пустой призрачный значок
        drop(c1);
        refresh_item(&srv, &items, &bus, &path, &tx);
        assert!(rx.try_recv().is_err());
    }
}
