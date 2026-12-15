// Настройки → телефон (модуль yami-connect): служба, имя этого компьютера, устройства (сопряжённые,
// просящие, рядом, по адресу), что пускать с телефона и на него, кнопки всплывашки и виджета, команды с
// телефона. Настройки службы — её файл ~/.config/yami/connect.json: шелл правит ключ и зовёт
// `yami-connect reload`; кнопки — настройки шелла (`phoneButtons`, `phoneWidget`, `phoneCustom`).

use crate::app::{App, SKind, State};
use crate::font::PX;
use crate::gfx::R;
use crate::phone::{cfg_bool, PDev, PhoneBtn, BUTTONS, ICONS, MAX_CUSTOM, MAX_POPUP, MAX_WIDGET};
use crate::settings::{opt_btn, title};
use crate::ui::{Act, Field, Tone, Ui};
use serde_json::{json, Value};

type ToggleGroup<'a> = (&'a str, &'a [(&'a str, &'a str, &'a str)]);

/// переключатели: ключ connect.json, надпись, подсказка
const TOGGLES: &[ToggleGroup<'_>] = &[
    (
        "уведомления и звонки",
        &[
            ("notifications", "уведомления телефона", "здесь, с ответом и кнопками"),
            ("calls", "звонки", "кто звонит, «без звука»"),
            ("pauseOnCall", "пауза на звонок", "музыка встанет и пойдёт дальше"),
        ],
    ),
    (
        "буфер и файлы",
        &[
            ("clipIn", "буфер с телефона", "скопировал там — вставляешь тут"),
            ("clipOut", "буфер на телефон", "сам, при каждом копировании"),
            ("openReceived", "открывать присланное", "если телефон так попросил"),
        ],
    ),
    (
        "телефон как пульт",
        &[
            ("mediaRemote", "музыка компьютера", "плееры здесь — кнопки там"),
            ("volumeRemote", "громкость компьютера", "ползунок на телефоне"),
            ("findMe", "найти компьютер", "звук по кнопке с телефона"),
            ("sendBattery", "заряд ноутбука", "виден на телефоне"),
        ],
    ),
];

const LOW: &[i64] = &[0, 10, 15, 20, 30];

pub fn tab(ui: &mut Ui, st: &State, b: R) {
    let t = ui.t;
    let p = &st.phone;
    let c = &p.cfg;
    let half = (b.w - 20) / 2;
    let x2 = b.x + half + 20;
    let mut y = title(ui, b.x, b.y, b.w, "этот компьютер");
    let enabled = c["enabled"].as_bool().unwrap_or(true);
    let status = if !enabled {
        crate::i18n::tr("выключена").to_string()
    } else if p.up {
        crate::tf!("работает · порт {}", "running · port {}", "em execução · porta {}", p.s.port)
    } else {
        crate::i18n::tr("не запущена").to_string()
    };
    ui.toggle(R::new(b.x, y, half, 40), "служба телефона", &status, enabled && p.up, Act::PhoneCfg("enabled"));
    let name = if p.s.name.is_empty() { c["name"].as_str().unwrap_or("").to_string() } else { p.s.name.clone() };
    let focus = st.field_focus == Some("ph_name");
    ui.field(R::new(x2, y + 7, half, 26), &p.name_f, &crate::tf!("имя для телефона: {}", "name on the phone: {}", "nome no celular: {}", name), focus, false, Act::SField("ph_name"));
    y += 48;
    if let Some(f) = &p.s.firewall {
        ui.wrap(PX, R::new(b.x, y, b.w, 40), "файрвол закрывает порты 1714–1764: телефон не достучится. Открой их в терминале:", t.warn, 2);
        y += 44;
        ui.cv.fill(R::new(b.x, y, b.w - 180, 44), t.code_bg);
        ui.wrap(PX, R::new(b.x + 6, y + 2, b.w - 192, 40), f, t.text, 2);
        ui.button(R::new(b.right() - 170, y + 9, 170, 26), "скопировать", "copy", Tone::Ghost, false, true, Act::Phone("copyfw"));
        y += 54;
    }
    if !p.err.is_empty() && p.err_at.is_some_and(|a| a.elapsed().as_secs() < 8) {
        ui.cv.text_in(ui.f, PX, R::new(b.x, y, b.w, 20), &p.err, t.warn);
        y += 26;
    }

    y = title(ui, b.x, y, b.w, "устройства");
    if !p.up {
        ui.text_in(PX, R::new(b.x, y, b.w, 20), "служба не запущена: включи её выше", t.text_faint);
        y += 28;
    } else {
        let devs: Vec<&PDev> = p.s.devices.iter().collect();
        if devs.is_empty() {
            ui.wrap(PX, R::new(b.x, y, b.w, 40), "никого: поставь на телефон KDE Connect (F-Droid или Google Play) и открой его в этой же сети", t.text_faint, 2);
            y += 44;
        }
        for d in devs.iter().filter(|d| d.paired || !d.pairing.is_empty()).chain(devs.iter().filter(|d| !d.paired && d.pairing.is_empty() && d.online)).take(12) {
            row(ui, d, R::new(b.x, y, b.w, 36));
            y += 40;
        }
        let af = st.field_focus == Some("ph_addr");
        ui.field(R::new(b.x, y, half - 60, 26), &p.addr_f, "адрес: 192.168.1.23", af, false, Act::SField("ph_addr"));
        ui.button(R::new(b.x + half - 50, y, 140, 26), "постучаться", "send", Tone::Ghost, false, !p.addr_f.text.trim().is_empty(), Act::SCycle("ph_addr_apply"));
        ui.button(R::new(b.x + half + 100, y, half - 80, 26), "искать снова", "search", Tone::Ghost, false, true, Act::Phone("announce"));
        y += 40;
    }

    for (head, list) in TOGGLES {
        y = title(ui, b.x, y, b.w, head);
        for (i, (k, name, hint)) in list.iter().enumerate() {
            let x = if i % 2 == 0 { b.x } else { x2 };
            ui.toggle(R::new(x, y, half, 40), name, hint, cfg_bool(c, k), Act::PhoneCfg(k));
            if i % 2 == 1 || i + 1 == list.len() {
                y += 46;
            }
        }
        if *head == "уведомления и звонки" {
            let low = c["lowBattery"].as_i64().unwrap_or(15);
            let v = if low == 0 { crate::i18n::tr("молчать").to_string() } else { format!("{low}%") };
            crate::settings::opt_btn(ui, R::new(b.x, y, half, 26), "мало заряда", &v, Act::PhoneCfg("lowBattery"));
            let mf = st.field_focus == Some("ph_mute");
            let muted = c["muteApps"].as_array().map(|a| a.iter().filter_map(|x| x.as_str()).collect::<Vec<_>>().join(", ")).unwrap_or_default();
            let ph = if muted.is_empty() { crate::i18n::tr("тихие приложения: Gmail, …").to_string() } else { muted };
            ui.field(R::new(x2, y, half, 26), &p.mute_f, &ph, mf, false, Act::SField("ph_mute"));
            y += 40;
        }
        if *head == "буфер и файлы" {
            let df = st.field_focus == Some("ph_dir");
            let dir = c["downloadDir"].as_str().filter(|s| !s.is_empty()).map(String::from).unwrap_or_else(|| crate::i18n::tr("присланное — в «Загрузки»").to_string());
            ui.field(R::new(b.x, y, half, 26), &p.dir_f, &dir, df, false, Act::SField("ph_dir"));
            ui.button(R::new(x2, y, 160, 26), "выбрать папку", "folder", Tone::Ghost, false, crate::proc::have("yami-files"), Act::SCycle("ph_dir_pick"));
            y += 40;
        }
    }

    y = buttons(ui, st, b, y);
    y = title(ui, b.x, y, b.w, "команды с телефона");
    let cmds = c["commands"].as_array().cloned().unwrap_or_else(default_commands);
    for (i, cmd) in cmds.iter().enumerate().take(16) {
        let r = R::new(b.x, y, b.w, 30);
        ui.cv.fill(r, t.surface);
        let nw = ui.cv.text_in(ui.f, PX, R::new(r.x + 8, r.y, half - 16, r.h), cmd["name"].as_str().unwrap_or(""), t.text);
        ui.cv.text_in(ui.f, PX, R::new(r.x + 20 + nw.max(half / 2), r.y, r.w - nw.max(half / 2) - 60, r.h), cmd["command"].as_str().unwrap_or(""), t.text_faint);
        ui.ghost(R::new(r.right() - 28, r.y + 4, 24, 22), "trash", Act::PhoneCmdDel(i));
        y += 34;
    }
    let (nf, cf) = (st.field_focus == Some("ph_cmd_name"), st.field_focus == Some("ph_cmd"));
    ui.field(R::new(b.x, y, half - 60, 26), &p.cmd_name_f, "имя: выключить экран", nf, false, Act::SField("ph_cmd_name"));
    ui.field(R::new(b.x + half - 50, y, half + 50 - 110, 26), &p.cmd_f, "команда для sh -c", cf, false, Act::SField("ph_cmd"));
    ui.button(R::new(b.right() - 100, y, 100, 26), "добавить", "plus", Tone::Plain, false, !p.cmd_f.text.trim().is_empty(), Act::PhoneCmdAdd);
    y += 36;
    ui.wrap(PX, R::new(b.x, y, b.w, 40), "команды видны на телефоне в «Выполнить команду»; запускаются как sh -c от твоего имени", t.text_faint, 2);
}

/// кнопки всплывашки (слева) и виджета (справа) по местам, свои кнопки и строка для новой
fn buttons(ui: &mut Ui, st: &State, b: R, y: i32) -> i32 {
    let t = ui.t;
    let p = &st.phone;
    let s = &st.set;
    let half = (b.w - 20) / 2;
    let x2 = b.x + half + 20;
    let mut y = title(ui, b.x, y, b.w, "кнопки всплывашки и виджета");
    ui.text_in(PX, R::new(b.x, y, half, 20), "всплывашка", t.red);
    ui.text_in(PX, R::new(x2, y, half, 20), "виджет", t.red);
    y += 24;
    let name = |id: Option<&String>| id.map(|i| crate::phone::button_name(st, i)).filter(|n| !n.is_empty()).unwrap_or_else(|| "—".into());
    for i in 0..MAX_POPUP {
        let r = R::new(b.x, y + i as i32 * 32, half, 26);
        opt_btn(ui, r, &(i + 1).to_string(), &name(s.phone_buttons.get(i)), Act::PhoneSlot(0, i));
        if i < MAX_WIDGET {
            let r = R::new(x2, y + i as i32 * 32, half, 26);
            opt_btn(ui, r, &(i + 1).to_string(), &name(s.phone_widget.get(i)), Act::PhoneSlot(1, i));
        }
    }
    let wy = y + MAX_WIDGET as i32 * 32;
    ui.wrap(PX, R::new(x2, wy + 2, half, 60), "средний виджет — три первые, большой — четыре; «—» убирает кнопку", t.text_faint, 3);
    y += MAX_POPUP as i32 * 32 + 8;
    ui.text_in(PX, R::new(b.x, y, b.w, 20), "свои кнопки", t.red);
    y += 26;
    for (i, c) in s.phone_custom.iter().enumerate() {
        let r = R::new(b.x, y, b.w, 30);
        ui.cv.fill(r, t.surface);
        ui.ghost(R::new(r.x + 4, r.y + 4, 24, 22), &c.icon, Act::PhoneBtnIcon(i));
        let nw = ui.cv.text_in(ui.f, PX, R::new(r.x + 36, r.y, half - 44, r.h), &c.name, t.text);
        ui.cv.text_in(ui.f, PX, R::new(r.x + 48 + nw.max(half / 2), r.y, r.w - nw.max(half / 2) - 90, r.h), &c.cmd, t.text_faint);
        ui.ghost(R::new(r.right() - 28, r.y + 4, 24, 22), "trash", Act::PhoneBtnDel(i));
        y += 34;
    }
    if s.phone_custom.len() < MAX_CUSTOM {
        let icon = ICONS.get(p.btn_icon).copied().unwrap_or(ICONS[0]);
        ui.button(R::new(b.x, y, 30, 26), "", icon, Tone::Plain, false, true, Act::PhoneBtnIcon(usize::MAX));
        let (nf, cf) = (st.field_focus == Some("ph_btn_name"), st.field_focus == Some("ph_btn_cmd"));
        ui.field(R::new(b.x + 36, y, half - 96, 26), &p.btn_name_f, "подпись: свет", nf, false, Act::SField("ph_btn_name"));
        ui.field(R::new(b.x + half - 50, y, half + 50 - 110, 26), &p.btn_cmd_f, "команда для sh -c", cf, false, Act::SField("ph_btn_cmd"));
        ui.button(R::new(b.right() - 100, y, 100, 26), "добавить", "plus", Tone::Plain, false, !p.btn_cmd_f.text.trim().is_empty(), Act::PhoneBtnAdd);
        y += 34;
    }
    y += ui.wrap(PX, R::new(b.x, y, b.w, 60), "своя кнопка запускает команду через sh -c от твоего имени; $YAMI_PHONE — какой телефон показан: yami-connect send ~/file --to \"$YAMI_PHONE\"", t.text_faint, 3);
    y + 16
}

fn default_commands() -> Vec<Value> {
    vec![json!({"name": "lock the screen", "command": "loginctl lock-session"}), json!({"name": "suspend", "command": "systemctl suspend"})]
}

/// строка устройства: значок, имя, состояние, заряд; справа — что можно сделать
fn row(ui: &mut Ui, d: &PDev, r: R) {
    let t = ui.t;
    ui.cv.fill(r, if d.online { t.surface_hi } else { t.surface });
    ui.cv.icon(if d.kind == "phone" || d.kind == "tablet" { "phone" } else { "screen" }, r.x + 10, r.cy() - 7, 2, if d.online { t.ember } else { t.text_dim });
    let nw = ui.cv.text_in(ui.f, PX, R::new(r.x + 34, r.y, r.w / 2 - 40, r.h), &d.name, if d.online { t.text_hi } else { t.text });
    let mut x = r.x + 34 + nw + 12;
    let what = if d.pairing == "incoming" {
        crate::tf!("код {}", "code {}", "código {}", d.code)
    } else if d.pairing == "asked" {
        crate::tf!("ждём · {}", "waiting · {}", "aguardando · {}", d.code)
    } else if d.paired && d.online {
        crate::i18n::tr("на связи").to_string()
    } else if d.paired {
        crate::i18n::tr("не на связи").to_string()
    } else {
        crate::i18n::tr("рядом").to_string()
    };
    x += ui.cv.text_in(ui.f, PX, R::new(x, r.y, r.w - x + r.x - 250, r.h), &what, if d.pairing.is_empty() { t.text_faint } else { t.ember }) + 12;
    if let Some(b) = d.battery.filter(|_| d.online) {
        ui.cv.battery(x, r.cy() - 7, 2, b.charge as f32 / 100.0, t.text_dim, if b.charge <= 15 { t.warn } else { t.ok }, t.surface_hi.lerp(t.border, 0.45));
        ui.text_in(PX, R::new(x + 28, r.y, 60, r.h), &format!("{}%", b.charge), t.text_dim);
    }
    let bw = 116;
    if d.pairing == "incoming" {
        ui.button(R::new(r.right() - 2 * bw - 12, r.y + 4, bw, r.h - 8), "принять", "check", Tone::Primary, false, true, Act::Phone("accept"));
        ui.button(R::new(r.right() - bw - 4, r.y + 4, bw, r.h - 8), "отклонить", "close", Tone::Plain, false, true, Act::Phone("reject"));
    } else if d.pairing == "asked" {
        ui.button(R::new(r.right() - bw - 4, r.y + 4, bw, r.h - 8), "отменить", "close", Tone::Plain, false, true, Act::Phone("reject"));
    } else if d.paired {
        ui.button(R::new(r.right() - bw - 4, r.y + 4, bw, r.h - 8), "забыть", "trash", Tone::Ghost, false, true, Act::PhoneForget(d.id.clone()));
    } else {
        ui.button(R::new(r.right() - bw - 4, r.y + 4, bw, r.h - 8), "сопрячь", "link", Tone::Plain, false, true, Act::PhonePair(d.id.clone()));
    }
}

impl App {
    /// вкладку открыли: перечитать настройки службы
    pub fn phone_tab_open(&mut self) {
        self.st.phone.cfg = crate::phone::cfg_load();
    }

    /// записать connect.json и попросить службу перечитать
    fn phone_cfg_save(&mut self) {
        let text = serde_json::to_string_pretty(&self.st.phone.cfg).unwrap_or_default() + "\n";
        let _ = crate::config::write_atomic(&crate::phone::cfg_path(), &text);
        if self.st.phone.up {
            self.phone_cmd(json!({"cmd": "reload"}));
        }
        self.dirty(&SKind::Modal);
    }

    pub fn phone_click(&mut self, a: Act) {
        match a {
            Act::Phone(w) => self.phone_do(w),
            Act::PhonePair(id) => {
                self.st.phone.pick = id.clone();
                self.phone_cmd(json!({"cmd": "pair", "dev": id}));
            }
            Act::PhoneForget(id) => self.phone_cmd(json!({"cmd": "unpair", "dev": id})),
            Act::PhoneCancel(id) => self.phone_cmd(json!({"cmd": "cancel", "transfer": id})),
            Act::PhoneNote(key, what) => {
                let Some(d) = self.st.phone.dev() else { return };
                let dev = d.id.clone();
                if what == "reply" {
                    let (app, title) = d.notes.iter().find(|n| n.key == key).map(|n| (n.app.clone(), if n.title.is_empty() { n.text.clone() } else { n.title.clone() })).unwrap_or_default();
                    self.close_popup();
                    self.reply_phone(dev, key, app, title);
                } else {
                    self.phone_cmd(json!({"cmd": "note-dismiss", "dev": dev, "key": key}));
                }
            }
            Act::PhoneCfg(k) => {
                if self.st.phone.cfg.is_null() || !self.st.phone.cfg.is_object() {
                    self.st.phone.cfg = crate::phone::cfg_load();
                }
                if k == "enabled" {
                    let on = !(self.st.phone.cfg["enabled"].as_bool().unwrap_or(true) && self.st.phone.up);
                    self.st.phone.cfg["enabled"] = json!(on);
                    let text = serde_json::to_string_pretty(&self.st.phone.cfg).unwrap_or_default() + "\n";
                    let _ = crate::config::write_atomic(&crate::phone::cfg_path(), &text);
                    if on {
                        App::spawn(&["yami-connect".to_string()]);
                    } else {
                        self.phone_cmd(json!({"cmd": "quit"}));
                    }
                    self.dirty(&SKind::Modal);
                    return;
                }
                if k == "lowBattery" {
                    let cur = self.st.phone.cfg["lowBattery"].as_i64().unwrap_or(15);
                    let i = LOW.iter().position(|v| *v == cur).map(|i| (i + 1) % LOW.len()).unwrap_or(0);
                    self.st.phone.cfg["lowBattery"] = json!(LOW[i]);
                } else {
                    let v = cfg_bool(&self.st.phone.cfg, k);
                    self.st.phone.cfg[k] = json!(!v);
                }
                self.phone_cfg_save();
            }
            Act::PhoneSlot(which, i) => self.phone_slot(which, i, 1),
            Act::PhoneBtnIcon(i) => {
                let next = |cur: &str| ICONS[(ICONS.iter().position(|x| *x == cur).map_or(0, |k| k + 1)) % ICONS.len()];
                if i == usize::MAX {
                    self.st.phone.btn_icon = (self.st.phone.btn_icon + 1) % ICONS.len();
                    self.dirty(&SKind::Modal);
                } else if let Some(b) = self.st.set.phone_custom.get_mut(i) {
                    b.icon = next(&b.icon).into();
                    self.settings_changed();
                }
            }
            Act::PhoneBtnAdd => {
                let p = &mut self.st.phone;
                let cmd = p.btn_cmd_f.text.trim().to_string();
                if cmd.is_empty() || self.st.set.phone_custom.len() >= MAX_CUSTOM {
                    return;
                }
                let name: String = p.btn_name_f.text.trim().chars().take(32).collect();
                let icon = ICONS.get(p.btn_icon).copied().unwrap_or(ICONS[0]).to_string();
                p.btn_cmd_f.clear();
                p.btn_name_f.clear();
                self.st.field_focus = None;
                let s = &mut self.st.set;
                s.phone_custom.push(PhoneBtn { name, icon, cmd });
                // новая кнопка сразу во всплывашке, если там есть место
                let id = format!("c:{}", s.phone_custom.len() - 1);
                if s.phone_buttons.len() < MAX_POPUP {
                    s.phone_buttons.push(id);
                }
                self.settings_changed();
            }
            Act::PhoneBtnDel(i) => {
                let s = &mut self.st.set;
                if i >= s.phone_custom.len() {
                    return;
                }
                s.phone_custom.remove(i);
                // ссылки c:N на места: удалённая уходит, следующие сдвигаются
                for list in [&mut s.phone_buttons, &mut s.phone_widget] {
                    list.retain(|x| *x != format!("c:{i}"));
                    for x in list.iter_mut() {
                        if let Some(j) = x.strip_prefix("c:").and_then(|j| j.parse::<usize>().ok()).filter(|j| *j > i) {
                            *x = format!("c:{}", j - 1);
                        }
                    }
                }
                self.settings_changed();
            }
            Act::PhoneCmdDel(i) => {
                let mut list = self.st.phone.cfg["commands"].as_array().cloned().unwrap_or_else(default_commands);
                if i < list.len() {
                    list.remove(i);
                }
                self.st.phone.cfg["commands"] = Value::Array(list);
                self.phone_cfg_save();
            }
            Act::PhoneCmdAdd => {
                let cmd = self.st.phone.cmd_f.text.trim().to_string();
                if cmd.is_empty() {
                    return;
                }
                let name = self.st.phone.cmd_name_f.text.trim().to_string();
                let mut list = self.st.phone.cfg["commands"].as_array().cloned().unwrap_or_else(default_commands);
                list.push(json!({"name": if name.is_empty() { cmd.clone() } else { name }, "command": cmd}));
                self.st.phone.cfg["commands"] = Value::Array(list);
                self.st.phone.cmd_f.clear();
                self.st.phone.cmd_name_f.clear();
                self.st.field_focus = None;
                self.phone_cfg_save();
            }
            _ => {}
        }
    }

    /// Enter в поле вкладки или кнопка рядом с ним
    pub fn phone_field_apply(&mut self, f: &str) {
        let p = &mut self.st.phone;
        match f {
            "ph_name" => {
                let n: String = p.name_f.text.trim().chars().take(32).collect();
                p.cfg["name"] = json!(n);
                p.name_f.clear();
            }
            "ph_dir" => {
                p.cfg["downloadDir"] = json!(p.dir_f.text.trim());
                p.dir_f.clear();
            }
            "ph_mute" => {
                let apps: Vec<String> = p.mute_f.text.split(',').map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect();
                p.cfg["muteApps"] = json!(apps);
                p.mute_f.clear();
            }
            "ph_addr" | "ph_addr_apply" => {
                let a = p.addr_f.text.trim().to_string();
                if a.parse::<std::net::IpAddr>().is_err() {
                    self.phone_err(crate::i18n::tr("это не адрес: нужно вроде 192.168.1.23").to_string());
                    return;
                }
                p.addr_f.clear();
                self.st.field_focus = None;
                self.phone_cmd(json!({"cmd": "connect", "addr": a}));
                return;
            }
            "ph_cmd_name" | "ph_cmd" => {
                self.phone_click(Act::PhoneCmdAdd);
                return;
            }
            "ph_btn_name" | "ph_btn_cmd" => {
                self.phone_click(Act::PhoneBtnAdd);
                return;
            }
            _ => return,
        }
        self.st.field_focus = None;
        self.phone_cfg_save();
    }

    /// место кнопки: следующая из тех, что ещё не стоят в этом ряду; «—» убирает место (d = ±1)
    pub fn phone_slot(&mut self, which: u8, i: usize, d: i32) {
        let s = &mut self.st.set;
        let n = s.phone_custom.len();
        let max = if which == 0 { MAX_POPUP } else { MAX_WIDGET };
        let list = if which == 0 { &mut s.phone_buttons } else { &mut s.phone_widget };
        let cur = list.get(i).cloned().unwrap_or_default();
        let mut opts: Vec<String> = vec![String::new()];
        opts.extend(BUTTONS.iter().map(|b| b.0.to_string()).chain((0..n).map(|k| format!("c:{k}"))).filter(|id| *id == cur || !list.contains(id)));
        let k = opts.iter().position(|x| *x == cur).unwrap_or(0) as i32;
        let next = opts[(k + d).rem_euclid(opts.len() as i32) as usize].clone();
        match (next.is_empty(), i < list.len()) {
            (true, true) => drop(list.remove(i)),
            (false, true) => list[i] = next,
            (false, false) if list.len() < max => list.push(next),
            _ => return,
        }
        self.settings_changed();
    }

    /// выбранная папка для присланного
    pub fn phone_dir_set(&mut self, p: String) {
        if !self.st.phone.cfg.is_object() {
            self.st.phone.cfg = crate::phone::cfg_load();
        }
        self.st.phone.cfg["downloadDir"] = json!(yami_px::paths::pretty(std::path::Path::new(&p)));
        self.phone_cfg_save();
    }

    /// папка для присланного через выбор yami-files (в своей нити)
    pub fn phone_dir_pick(&mut self) {
        let tx = self.tx.clone();
        std::thread::spawn(move || {
            let Ok(o) = std::process::Command::new("yami-files").args(["--pick", "dir"]).output() else { return };
            let p = String::from_utf8_lossy(&o.stdout).trim().to_string();
            if !o.status.success() || p.is_empty() {
                return;
            }
            let p = crate::icons::uri_path(&p).map(|x| x.display().to_string()).unwrap_or(p);
            let _ = tx.send(crate::app::Msg::PhoneDir(p));
        });
    }
}

/// поле вкладки по ключу (ввод в нём)
pub fn field<'a>(st: &'a mut State, f: &str) -> Option<&'a mut Field> {
    let p = &mut st.phone;
    Some(match f {
        "ph_name" => &mut p.name_f,
        "ph_dir" => &mut p.dir_f,
        "ph_addr" => &mut p.addr_f,
        "ph_mute" => &mut p.mute_f,
        "ph_cmd_name" => &mut p.cmd_name_f,
        "ph_cmd" => &mut p.cmd_f,
        "ph_btn_name" => &mut p.btn_name_f,
        "ph_btn_cmd" => &mut p.btn_cmd_f,
        _ => return None,
    })
}
