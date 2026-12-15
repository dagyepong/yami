// Командная строка: `yami <команда>` (ссылка ~/.local/bin/yami → yami-shell) и то же самое
// через `yami-shell <команда>`. Без команды `yami` печатает справку, а `yami-shell` запускает
// шелл (так его зовёт niri). Справка — в цветах палитры, на языке шелла; NO_COLOR — без цвета.
// Команды для настроек — cli.rs, проверка системы — doctor.rs, обновления — update.rs.
// i18n: inline pairs

use crate::config::Settings;
use std::io::IsTerminal;

/// раскраска терминала: акцент палитры (truecolor), тусклый, жирный, итоги проверок
pub struct Sty {
    on: bool,
    acc: (u8, u8, u8),
}

impl Sty {
    pub fn new(s: &Settings) -> Sty {
        let on = std::io::stdout().is_terminal() && std::env::var_os("NO_COLOR").is_none() && std::env::var("TERM").map(|t| t != "dumb").unwrap_or(true);
        let a = s.accent_rgb();
        Sty { on, acc: ((a >> 16) as u8, (a >> 8) as u8, a as u8) }
    }
    fn wrap(&self, code: &str, s: &str) -> String {
        if self.on {
            format!("\x1b[{code}m{s}\x1b[0m")
        } else {
            s.to_string()
        }
    }
    pub fn acc(&self, s: &str) -> String {
        self.wrap(&format!("38;2;{};{};{}", self.acc.0, self.acc.1, self.acc.2), s)
    }
    pub fn head(&self, s: &str) -> String {
        self.wrap(&format!("1;38;2;{};{};{}", self.acc.0, self.acc.1, self.acc.2), s)
    }
    pub fn bold(&self, s: &str) -> String {
        self.wrap("1", s)
    }
    pub fn dim(&self, s: &str) -> String {
        self.wrap("2", s)
    }
    pub fn ok(&self, s: &str) -> String {
        self.wrap("32", s)
    }
    pub fn warn(&self, s: &str) -> String {
        self.wrap("33", s)
    }
    pub fn bad(&self, s: &str) -> String {
        self.wrap("31", s)
    }
    /// цветной квадратик (образец палитры)
    pub fn swatch(&self, rgb: u32) -> String {
        if self.on {
            format!("\x1b[38;2;{};{};{}m██\x1b[0m", (rgb >> 16) as u8, (rgb >> 8) as u8, rgb as u8)
        } else {
            String::new()
        }
    }
    /// «▪ заголовок» и строки «  имя   что делает»
    pub fn section(&self, name: &str) {
        println!("\n {} {}", self.acc("▪"), self.head(&name.to_uppercase()));
    }
    pub fn row(&self, cmd: &str, what: &str) {
        // длинная команда — на своей строке, описание под ней в той же колонке
        let n = cmd.chars().count();
        if n >= 24 {
            println!("   {}\n   {}{}", self.bold(cmd), " ".repeat(24), self.dim(what));
        } else {
            println!("   {}{}{}", self.bold(cmd), " ".repeat(24 - n), self.dim(what));
        }
    }
}

fn banner(y: &Sty) {
    println!();
    println!(" {} {}  {}", y.acc("▚▞"), y.head(&format!("YAMI {}", env!("CARGO_PKG_VERSION"))), y.dim(&crate::tf!("пиксельный рабочий стол для {}", "pixel desktop for {}", "desktop em pixel para {}", crate::comp::name(crate::comp::running()))));
}

fn help(y: &Sty, me: &str) {
    banner(y);
    println!("\n {}  {me} {} {}", y.dim(&crate::tf!("как", "usage", "uso")), y.acc(&crate::tf!("<команда>", "<command>", "<comando>")), y.dim(&crate::tf!("[аргументы]", "[args]", "[argumentos]")));
    y.section(&crate::tf!("сеанс", "session", "sessão"));
    y.row("open <panel>", &crate::tf!("launcher clipboard settings[:вкладка] power lock screenshot …", "launcher clipboard settings[:tab] power lock screenshot …", "launcher clipboard settings[:tab] power lock screenshot …"));
    y.row("msg <cmd>", &crate::tf!("прямая команда шеллу (yami help msg)", "a raw command to the running shell (yami help msg)", "um comando direto para o shell em execução (yami help msg)"));
    y.row("setup [step]", &crate::tf!("первая настройка заново: язык, вид, бар, клавиши, niri, модули (шаг: modules, niri…)", "the first-run setup again: language, look, bar, keys, niri, modules (step: modules, niri…)", "a configuração inicial de novo: idioma, visual, barra, atalhos, niri, módulos (passo: modules, niri…)"));
    y.row("restart", &crate::tf!("перезапустить шелл (подождёт, если играешь)", "restart the shell (waits while you play)", "reiniciar o shell (aguarda enquanto você joga)"));
    y.row("status", &crate::tf!("что работает: шелл, портал, niri, службы D-Bus", "what is running: shell, portal, niri, D-Bus services", "o que está em execução: shell, portal, niri e serviços D-Bus"));
    y.row("run", &crate::tf!("запустить шелл (так делает niri)", "run the shell (niri does this)", "iniciar o shell (o niri faz isso)"));
    y.section(&crate::tf!("вид", "look", "visual"));
    y.row("palette [name|#hex]", &crate::tf!("палитры или сменить: blood ash sakura …", "list palettes or switch: blood ash sakura …", "listar paletas ou trocar: blood ash sakura …"));
    y.row("palette show | export NAME", &crate::tf!("все цвета палитры с HEX; сохранить её как тему", "every colour of the palette with its hex; keep it as a theme", "todas as cores da paleta com o hex; guardá-la como tema"));
    y.row("wallpaper [path]", &crate::tf!("свои обои; без пути — пиксельные из палитры", "own picture; no path: the palette's pixel art", "imagem personalizada; sem caminho: pixel art da paleta"));
    y.row("icons [name|auto|add path]", &crate::tf!("наборы значков: список, сменить, поставить свой из архива или папки", "icon sets: list, switch, install your own from an archive or a folder", "conjuntos de ícones: listar, trocar, instalar o seu de um arquivo ou pasta"));
    y.row("cursor [name|size N|add path]", &crate::tf!("курсоры: yami, любой установленный, system; размер; свой набор", "cursors: yami, any installed one, system; size; your own set", "cursores: yami, qualquer instalado, system; tamanho; o seu conjunto"));
    y.section(&crate::tf!("настройки", "config", "configuração"));
    y.row("theme export | import FILE|URL", &crate::tf!("тема одним файлом: поделиться и поставить чужую (только вид)", "a theme as one file: share yours, apply others' (the look only)", "um tema em um arquivo: compartilhe o seu e aplique outros (apenas a aparência)"));
    y.row("theme save | list | apply NAME", &crate::tf!("свои темы: сохранить вид, список, применить (remove — удалить)", "your themes: keep the look, list, apply (remove deletes)", "seus temas: salvar o visual, listar e aplicar (remove exclui)"));
    y.row("backup [save [LABEL] | restore FILE]", &crate::tf!("резервные копии всех настроек: список, снять, вернуть (сама — раз в сутки)", "backups of every setting: list, take one, restore (one a day by itself)", "cópias de todas as configurações: listar, salvar, restaurar (uma por dia sozinha)"));
    y.row("templates [force NAME]", &crate::tf!("свои шаблоны: отрисовать и показать, что вышло (force — перезаписать изменённый руками)", "your templates: render them and show what came out (force overwrites one changed by hand)", "seus modelos: renderizar e mostrar o resultado (force sobrescreve um alterado à mão)"));
    y.row("export | import FILE", &crate::tf!("все настройки одним файлом: переезд на новую систему", "every setting as one file: move to a new system", "todas as configurações num arquivo: migrar para outro sistema"));
    y.row("config …", &crate::tf!("все настройки: list get set reset check path kdl", "every setting: list get set reset check path kdl", "todas as configurações: list get set reset check path kdl"));
    y.row("binds …", &crate::tf!("клавиши: list print write", "keybindings: list print write", "atalhos: list print write"));
    y.row("niri [connect|disconnect]", &crate::tf!("часть yami в конфиге niri: подключить одной строкой, убрать, состояние", "yami in niri's config: connect with one line, take out, status", "o yami na configuração do niri: conectar com uma linha, remover, estado"));
    y.row("hypr [connect|disconnect]", &crate::tf!("часть yami в конфиге Hyprland: подключить одной строкой, убрать, состояние", "yami in Hyprland's config: connect with one line, take out, status", "o yami na configuração do Hyprland: conectar com uma linha, remover, estado"));
    y.section(&crate::tf!("обслуживание", "maintenance", "manutenção"));
    y.row("update [check]", &crate::tf!("что нового в репозитории", "what is new upstream", "novidades no projeto original"));
    y.row("update apply", &crate::tf!("собрать и поставить новое (прежнее — в откат)", "build and install it (the old one is kept)", "compilar e instalar (a versão anterior é preservada)"));
    y.row("update rollback", &crate::tf!("вернуть то, что было до обновления", "go back to what was there before", "voltar ao que havia antes"));
    y.row("update status | log", &crate::tf!("что стоит, откуда, последний лог", "what is installed, from where, the last log", "o que está instalado, de onde veio e o último registro"));
    y.row("doctor", &crate::tf!("проверить зависимости и службы, сказать, чего нет", "check dependencies and services, say what is missing", "verificar dependências e serviços e informar o que falta"));
    y.row("doctor games", &crate::tf!("ntsync, gamemode, MangoHud: что есть и как добавить", "ntsync, gamemode, MangoHud: what is there, how to add it", "ntsync, gamemode e MangoHud: o que há e como adicionar"));
    y.row("ocr FILE", &crate::tf!("текст с картинки (как «текст» на скриншоте)", "text from an image (like «text» in screenshots)", "texto de uma imagem (como «texto» nas capturas de tela)"));
    y.row("report [-o FILE]", &crate::tf!("архив для issue: версии, doctor, журнал, конфиги без секретов", "an archive for an issue: versions, doctor, journal, configs without secrets", "um arquivo para relatar problemas: versões, diagnóstico, registros e configurações sem segredos"));
    y.row("login sync", &crate::tf!("отдать экрану входа вид шелла сейчас (шелл делает это сам)", "give the login screen the shell's look now (the shell does it by itself)", "dar agora à tela de login a aparência do shell (o shell faz isso sozinho)"));
    y.row("login status | log", &crate::tf!("экран входа: стоит ли, как прошёл последний запуск, его журнал", "the login screen: installed or not, how its last start went, its log", "a tela de login: instalada ou não, como foi a última inicialização, o log"));
    y.row("login preview", &crate::tf!("экран входа поверх стола (пароль yami или Esc)", "the login screen over the desktop (password yami or Esc)", "a tela de login sobre a área de trabalho (senha yami ou Esc)"));
    y.row("clean [--dry-run] [--all]", &crate::tf!("убрать кеш сборки: исходники yami-niri и target шелла (--all — ещё миниатюры и кеши)", "remove the build cache: yami-niri sources and the shell's target (--all also drops thumbnails and caches)", "remover o cache de compilação: código-fonte do yami-niri e target do shell (--all também remove miniaturas e caches)"));
    y.row("uninstall [--dry-run]", &crate::tf!("удалить yami и вернуть конфиги (настройки в ~/.config/yami останутся)", "remove yami and restore configs (settings in ~/.config/yami stay)", "remover o yami e restaurar configurações (as configurações em ~/.config/yami ficam)"));
    y.row("version", &crate::tf!("версии всех частей", "versions of every part", "versões de cada componente"));
    y.row("shot …", &crate::tf!("панели в PNG без Wayland (разработка)", "panels to PNG without Wayland (development)", "painéis em PNG sem Wayland (desenvolvimento)"));
    println!("\n {} {}", y.dim(&crate::tf!("подробнее:", "more:", "mais:")), y.dim(&crate::tf!("yami help <команда> · docs/CONFIG.md · NO_COLOR=1 — без цвета", "yami help <command> · docs/CONFIG.md · NO_COLOR=1 for plain output", "yami help <comando> · docs/CONFIG.md · NO_COLOR=1 para saída sem cores")));
    println!();
}

fn help_msg(y: &Sty) {
    y.section(&crate::tf!("команды шеллу", "shell commands", "comandos do shell"));
    for (c, ru, en) in [
        ("launcher | clipboard", "программы / буфер обмена", "apps / clipboard history"),
        ("launcher TEXT", "программы с набранным текстом: ?настройка, /файл, >команда", "apps with the text typed in: ?setting, /file, >command"),
        ("settings [tab]", "настройки (на вкладке)", "settings (on a tab)"),
        ("power | lock", "питание / заблокировать", "power menu / lock"),
        ("screenshot [area|window|screen] [s]", "скриншот, задержка в секундах", "screenshot, delay in seconds"),
        (&format!("popup {}", crate::popups::KINDS.join("|")), "всплывашка бара", "a bar popup"),
        ("bar | edit | stacking", "бар / правка виджетов / режим «стол»", "bar / edit widgets / desk mode"),
        ("minimize | restore", "свернуть / вернуть окно", "minimize / restore a window"),
        ("wallpaper [path] | curtain [on|off]", "обои / шторка для трансляций", "wallpaper / privacy curtain"),
        ("cast-hide", "щелчком по окну спрятать программу из трансляций (или вернуть)", "click a window to hide its app from screen sharing (or show it again)"),
        ("walls", "выбор обоев: картинки папки обоев", "wallpaper picker: the wallpaper folder's pictures"),
        ("media play-pause|next|previous|player", "плееру, что в баре; player — другой плеер", "to the player shown in the bar; player switches to another one"),
        ("profile", "следующий профиль питания", "next power profile"),
        ("night", "ночной свет вкл-выкл", "night light on-off"),
        ("control", "центр управления", "control center"),
        ("bright up|down|+N|-N|N", "яркость: экран ноутбука, иначе монитор по DDC/CI", "brightness: the laptop screen, else a monitor over DDC/CI"),
        ("reload | restart | quit", "перечитать настройки / перезапуск / выход", "reload settings / restart / quit"),
        ("ping", "жив ли шелл: ответит pong", "is the shell alive: answers pong"),
    ] {
        y.row(c, crate::i18n::select(ru, en));
    }
    println!();
}

fn help_open(y: &Sty) {
    y.section(&crate::tf!("что открыть", "what to open", "o que abrir"));
    y.row("launcher clipboard power walls", "");
    y.row("settings[:tab]", &crate::settings::tabs().map(|t| t.id).collect::<Vec<_>>().join(" "));
    y.row("screenshot[:area|window|screen]", "");
    y.row(&crate::popups::KINDS.join(" "), &crate::tf!("всплывашки бара", "bar popups", "painéis da barra"));
    println!();
}

fn help_update(y: &Sty) {
    y.section(&crate::tf!("обновления", "updates", "atualizações"));
    y.row("update [check]", &crate::tf!("git fetch своего клона (~/.local/share/yami/src), что нового", "git fetch of its own clone (~/.local/share/yami/src), what is new", "git fetch da própria cópia (~/.local/share/yami/src), novidades"));
    y.row("update apply [-y]", &crate::tf!("проверить подпись, собрать из исходников, поставить", "check the signature, build from source, install", "verificar a assinatura, compilar e instalar"));
    y.row("update rollback", &crate::tf!("вернуть программы и конфиги, что стояли до последнего обновления (сразу)", "bring back the programs and configs from before the last update (instant)", "traz de volta os programas e configurações anteriores à última atualização (instantâneo)"));
    y.row("update snapshots", &crate::tf!("точки отката: хранятся три последние", "the rollback points: the last three are kept", "os pontos de restauração: os três últimos são mantidos"));
    y.row("update list", &crate::tf!("выпуски, на которые можно перейти, и их подписи", "releases you can switch to and their signatures", "versões disponíveis para troca e suas assinaturas"));
    y.row("update to X.Y.Z", &crate::tf!("собрать и поставить выбранный подписанный выпуск", "build and install the chosen signed release", "compilar e instalar a versão assinada escolhida"));
    y.row("update status", &crate::tf!("версия, коммит, канал, источник", "version, commit, channel, source", "versão, commit, canal e código-fonte"));
    y.row("update log", &crate::tf!("лог последнего обновления", "the log of the last update", "registro da última atualização"));
    y.row("update need [--run]", &crate::tf!("пакеты, которых не хватает новым функциям: одна команда (--run — поставить)", "packages new features miss: one command (--run installs them)", "pacotes que faltam para as novidades: um comando (--run instala)"));
    println!("\n   {}", y.dim(&crate::tf!("канал, подписи, расписание: настройки → обновления или yami config set updateChannel main", "channel, signatures, schedule: settings → updates or yami config set updateChannel main", "canal, assinaturas e agendamento: configurações → atualizações ou yami config set updateChannel main")));
    println!();
}

/// команда шеллу понятна ему (App::ipc): опечатка — ошибка здесь, а не молчаливое «ok»
pub fn msg_ok(cmd: &str) -> bool {
    let mut w = cmd.split_whitespace();
    let head = w.next().unwrap_or("");
    let one = |w: &mut std::str::SplitWhitespace| w.next().is_none();
    match head {
        // лаунчер с набранным текстом: любые слова
        "launcher" => true,
        "clipboard" | "power" | "lock" | "bar" | "stacking" | "minimize" | "restore" | "edit" | "reload" | "quit" | "ping" | "restart" | "profile" | "night" | "walls" | "cast-hide" | "control" => one(&mut w),
        // яркость: up, down, +N, -N, N (проценты, «%» можно)
        "bright" => w.next().is_some_and(|a| matches!(a, "up" | "down") || a.trim_end_matches('%').trim_start_matches(['+', '-']).parse::<u32>().is_ok_and(|n| n <= 100)) && one(&mut w),
        "settings" => w.next().is_none_or(|t| crate::settings::find(t).is_some()) && one(&mut w),
        "welcome" => w.next().is_none_or(crate::welcome::has_step) && one(&mut w),
        "popup" => w.next().is_some_and(|k| crate::popups::KINDS.contains(&k)) && one(&mut w),
        "screenshot" => w.next().is_none_or(|m| matches!(m, "area" | "window" | "screen")) && w.next().is_none_or(|d| d.parse::<u32>().is_ok()) && one(&mut w),
        "curtain" => w.next().is_none_or(|a| matches!(a, "on" | "off" | "toggle")) && one(&mut w),
        "media" => w.next().is_some_and(|a| matches!(a, "play-pause" | "play" | "pause" | "stop" | "next" | "previous" | "player")) && one(&mut w),
        // путь к картинке (с пробелами) или пусто — пиксельные из палитры
        "wallpaper" => true,
        h => h.starts_with("update-"),
    }
}

/// шелл не отвечает — понятная ошибка вместо молчания (код 1: клавиша яркости тогда берёт brightnessctl)
fn send(y: &Sty, cmd: &str) -> i32 {
    if crate::ipc::send(cmd) {
        0
    } else {
        eprintln!(" {} {}", y.bad("✕"), crate::tf!("шелл не запущен (yami run или войди в свой сеанс)", "the shell is not running (yami run, or log into your session)", "o shell não está em execução (yami run ou entre na sua sessão)"));
        1
    }
}

fn open(y: &Sty, what: &str) -> i32 {
    let (a, b) = what.split_once(':').unwrap_or((what, ""));
    let cmd = match a {
        "launcher" | "clipboard" | "power" | "lock" | "walls" => a.to_string(),
        "settings" if b.is_empty() => "settings".into(),
        "settings" => format!("settings {b}"),
        "screenshot" => format!("screenshot {}", if b.is_empty() { "area" } else { b }).trim().to_string(),
        k if crate::popups::KINDS.contains(&k) => format!("popup {a}"),
        _ => {
            help_open(y);
            return 2;
        }
    };
    send(y, &cmd)
}

fn palette(y: &Sty, args: &[&str]) -> i32 {
    let mut s = Settings::load();
    match args.first() {
        None => {
            y.section(&crate::tf!("палитры", "palettes", "paletas"));
            let cur = s.accent_rgb();
            for p in crate::theme::PRESETS {
                let mark = if p.accent == cur { y.acc("●") } else { " ".into() };
                let name = if crate::i18n::translated() { p.id.to_string() } else { format!("{} · {}", p.id, p.name) }; // i18n-ok: preset names are Russian data
                println!("   {mark} {} {}  {}", y.swatch(p.accent), y.bold(&format!("{:<8}", p.id)), y.dim(&format!("#{:06x}  {name}", p.accent)));
            }
            if s.wall_accent {
                println!("   {} {} {}  {}", y.acc("●"), y.swatch(cur), y.bold(&format!("{:<8}", "wallpaper")), y.dim(&crate::tf!("#{:06x}  из обоев", "#{:06x}  from the wallpaper", "#{:06x}  do papel de parede", cur)));
            } else if crate::theme::PRESETS.iter().all(|p| p.accent != cur) {
                println!("   {} {} {}", y.acc("●"), y.swatch(cur), y.bold(&format!("#{cur:06x}")));
            }
            println!("\n   {}\n", y.dim(&crate::tf!("сменить: yami palette ash  ·  свой цвет: yami palette '#3a9fd0'  ·  из обоев: yami palette wallpaper", "switch: yami palette ash  ·  own colour: yami palette '#3a9fd0'  ·  from the wallpaper: yami palette wallpaper", "trocar: yami palette ash  ·  cor personalizada: yami palette '#3a9fd0'  ·  do papel de parede: yami palette wallpaper")));
            0
        }
        Some(&"show") => {
            // палитра как она есть (#31): все цвета palette.json с именами и HEX — то, что получают
            // программы и свои шаблоны ({{имя}})
            let p = crate::config::state_dir().join("palette.json");
            let Some(m) = std::fs::read_to_string(&p).ok().and_then(|t| serde_json::from_str::<serde_json::Value>(&t).ok()).and_then(|v| v.as_object().cloned()) else {
                eprintln!(" {} {}", y.bad("✕"), crate::tf!("палитры ещё нет: её пишет шелл", "no palette yet: the shell writes it", "ainda não há paleta: o shell a grava"));
                return 1;
            };
            y.section(&crate::tf!("палитра", "palette", "paleta"));
            for (k, v) in &m {
                let Some(h) = v.as_str().filter(|h| h.starts_with('#')) else { continue };
                let rgb = crate::theme::parse_hex(h).unwrap_or(0);
                println!("   {} {}  {}", y.swatch(rgb), y.bold(&format!("{k:<14}")), y.dim(h));
            }
            println!("\n   {}\n", y.dim(&crate::tf!("в шаблонах: {{{{имя}}}} · сохранить как тему: yami palette export ИМЯ", "in templates: {{{{name}}}} · keep as a theme: yami palette export NAME", "nos modelos: {{{{nome}}}} · guardar como tema: yami palette export NOME")));
            0
        }
        Some(&"export") => crate::bundle::run(y, "theme-save", &args[1..]),
        Some(&"wallpaper") => {
            // акцент из обоев (#26): его достаёт шелл, когда перечитает настройки, и пересчитывает с каждой новой картинкой
            s.wall_accent = true;
            if crate::config::write_atomic(&crate::config::settings_path(), &s.to_json()).is_err() {
                return 1;
            }
            println!(" {} {}", y.bold("wallpaper"), y.dim(&crate::tf!("— палитра пойдёт за обоями", "— the palette follows the wallpaper", "— a paleta acompanha o papel de parede")));
            0
        }
        Some(v) => {
            if crate::theme::parse_hex(v).is_some() {
                s.accent = v.to_string();
            } else if let Some(p) = crate::theme::PRESETS.iter().find(|p| p.id == *v) {
                s.palette = p.id.into();
                s.accent.clear();
            } else {
                eprintln!(" {} {}", y.bad("✕"), crate::tf!("нет такой палитры: {} (yami palette — список)", "no such palette: {} (yami palette lists them)", "paleta inexistente: {} (yami palette lista as opções)", v));
                return 2;
            }
            // выбрана руками: обои больше не перекрашивают
            s.wall_accent = false;
            if crate::config::write_atomic(&crate::config::settings_path(), &s.to_json()).is_err() {
                return 1;
            }
            println!(" {} {} {}", y.swatch(s.accent_rgb()), y.bold(v), y.dim(&crate::tf!("— шелл перекрасит всё сам", "— the shell recolours everything itself", "— o shell recolore tudo automaticamente")));
            0
        }
    }
}

fn version(y: &Sty) -> i32 {
    let st = crate::update::installed();
    let out = |c: &str| std::process::Command::new(c).arg("--version").output().ok().filter(|o| o.status.success()).map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string());
    banner(y);
    println!();
    let row = |k: &str, v: String| println!("   {}{}", y.dim(&format!("{k:<14}")), v);
    let commit: String = st.commit.chars().take(8).collect();
    row("yami", format!("{}{}", if st.version.is_empty() { env!("CARGO_PKG_VERSION") } else { &st.version }, if commit.is_empty() { String::new() } else { format!("  {}", y.dim(&commit)) }));
    row("yami-shell", env!("CARGO_PKG_VERSION").into());
    for b in ["yami-files", "yami-view", "yami-play", "yami-shot", "yami-agents", "yami-greet"] {
        // каждое из них ставится по выбору (компоненты установщика): нет — не беда
        row(b, out(b).map(|v| v.split_whitespace().last().unwrap_or("").to_string()).unwrap_or_else(|| y.dim(&crate::tf!("не установлен", "not installed", "não instalado"))));
    }
    row("niri", out("niri").unwrap_or_else(|| y.warn(&crate::tf!("не найден", "not found", "não encontrado"))));
    row(&crate::tf!("канал", "channel", "canal"), Settings::load().update_channel);
    row(&crate::tf!("источник", "source", "origem"), crate::update::short_repo(&st.repo));
    println!();
    0
}

fn status(y: &Sty) -> i32 {
    banner(y);
    crate::doctor::status(y);
    println!();
    0
}

fn restart(y: &Sty, force: bool) -> i32 {
    if !force && crate::lock::was_locked() {
        eprintln!(" {} {}", y.warn("!"), crate::tf!("экран заблокирован — не перезапускаю (yami restart --force)", "screen is locked: not restarting (yami restart --force)", "a tela está bloqueada: sem reiniciar (yami restart --force)"));
        return 3;
    }
    if !force && crate::niri::game_focused() {
        eprintln!(" {} {}", y.warn("!"), crate::tf!("в фокусе игра — не перезапускаю (yami restart --force)", "a game has focus: not restarting (yami restart --force)", "um jogo está em foco: sem reiniciar (yami restart --force)"));
        return 3;
    }
    send(y, "restart")
}

fn update(y: &Sty, args: &[&str]) -> i32 {
    if !crate::update::enabled() {
        eprintln!("{}", crate::update::managed_message());
        return 1;
    }
    let set = Settings::load();
    let notify = args.contains(&"--notify");
    let raw = args;
    let args: Vec<&str> = args.iter().copied().filter(|a| !a.starts_with('-')).collect();
    match args.first().copied().unwrap_or("check") {
        "check" => {
            println!(" {} {}", y.acc("▪"), crate::tf!("проверяю {}…", "checking {}…", "verificando {}…", crate::update::short_repo(&crate::update::installed().repo)));
            let i = crate::update::check(&set);
            let _ = crate::ipc::send("update-reload");
            if !i.err.is_empty() {
                eprintln!(" {} {}", y.bad("✕"), i.err);
                return 1;
            }
            if i.reference.is_empty() {
                println!(" {} {}", y.ok("✓"), crate::tf!("выпусков ещё нет; всё новое в main: yami config set updateChannel main", "no releases yet; everything new on main: yami config set updateChannel main", "ainda sem versões publicadas; novidades na main: yami config set updateChannel main"));
                return 0;
            }
            if !i.available {
                println!(" {} {}", y.ok("✓"), crate::tf!("всё свежее ({})", "up to date ({})", "atualizado ({})", i.latest));
                return 0;
            }
            println!(" {} {}  {}", y.head(&crate::tf!("доступно {}", "{} is available", "{} está disponível", i.latest)), y.dim(&i.reference), crate::update::sig_text(&i.sig));
            for n in i.notes() {
                println!("   {} {}", y.acc("·"), n);
            }
            if !i.sig_ok(&set.update_verify) {
                println!(" {} {}", y.warn("!"), crate::tf!("подпись не проходит правило «{}» — ставить не буду", "the signature fails the «{}» rule: it will not be installed", "a assinatura não atende à regra «{}»: não será instalado", set.update_verify));
            } else {
                println!("\n   {}", y.dim(&crate::tf!("поставить: yami update apply", "install: yami update apply", "instalar: yami update apply")));
            }
            0
        }
        "apply" => {
            let r = crate::update::apply(&set);
            let (ok, text) = match &r {
                Ok(t) => (true, t.clone()),
                Err(e) => (false, e.clone()),
            };
            if notify {
                let _ = crate::ipc::send(&format!("update-done {} {text}", if ok { "ok" } else { "fail" }));
            }
            if ok {
                // шелл перезапустил установщик (или подождёт игру)
                println!(" {} {text}", y.ok("✓"));
                0
            } else {
                eprintln!(" {} {text}", y.bad("✕"));
                1
            }
        }
        "rollback" => match crate::update::rollback() {
            Ok(t) => {
                if notify {
                    let _ = crate::ipc::send(&format!("update-done ok {t}"));
                }
                println!(" {} {t}", y.ok("✓"));
                0
            }
            Err(e) => {
                if notify {
                    let _ = crate::ipc::send(&format!("update-done fail {e}"));
                }
                eprintln!(" {} {e}", y.bad("✕"));
                1
            }
        },
        "snapshots" => {
            y.section(&crate::tf!("точки отката", "rollback points", "pontos de restauração"));
            let list = crate::update::snapshots();
            for (i, (d, v)) in list.iter().enumerate() {
                let name = d.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
                println!("   {} {}", y.acc(&format!("{name:<18}")), y.dim(&if i == 0 { format!("{v} · yami update rollback") } else { v.clone() }));
            }
            if list.is_empty() {
                println!("   {}", y.dim(&crate::tf!("пока нет: точка появляется перед обновлением", "none yet: one is made before an update", "ainda nenhum: um é criado antes de atualizar")));
            }
            println!();
            0
        }
        "list" => {
            let i = crate::update::check(&set);
            if !i.err.is_empty() {
                eprintln!(" {} {}", y.bad("✕"), i.err);
                return 1;
            }
            let cur = crate::update::installed().version;
            y.section(&crate::tf!("выпуски", "releases", "versões"));
            if let Some(p) = crate::update::prev_version() {
                println!("   {} {}", y.acc(&format!("{:<10}", "previous")), y.dim(&crate::tf!("сборка до последнего обновления ({}) · yami update rollback", "the build before the last update ({}) · yami update rollback", "a compilação anterior à última atualização ({}) · yami update rollback", p)));
            }
            for r in &i.releases {
                let mark = if r.version == cur { y.ok(&crate::tf!("стоит", "installed", "instalado")) } else if r.sig.starts_with("good:") || r.sig == "nokeys" || r.sig == "off" { y.dim(&format!("yami update to {}", r.version)) } else { y.bad(&crate::tf!("не ставится", "will not install", "não será instalado")) };
                println!("   {:<10} {}  {}", r.tag, crate::update::sig_text(&r.sig), mark);
            }
            if i.releases.is_empty() {
                println!("   {}", y.dim(&crate::tf!("выпусков ещё нет", "no releases yet", "ainda sem versões publicadas")));
            }
            println!();
            0
        }
        "to" => {
            let Some(want) = args.get(1) else {
                eprintln!(" {} {}", y.bad("✕"), crate::tf!("какую версию? yami update list", "which version? yami update list", "qual versão? yami update list"));
                return 2;
            };
            let r = crate::update::install_tag(&set, want);
            let (ok, text) = match &r {
                Ok(t) => (true, t.clone()),
                Err(e) => (false, e.clone()),
            };
            if notify {
                let _ = crate::ipc::send(&format!("update-done {} {text}", if ok { "ok" } else { "fail" }));
            }
            if ok {
                println!(" {} {text}", y.ok("✓"));
                0
            } else {
                eprintln!(" {} {text}", y.bad("✕"));
                1
            }
        }
        "status" => {
            let st = crate::update::installed();
            y.section(&crate::tf!("установлено", "installed", "instalado"));
            let row = |k: &str, v: &str| println!("   {}{}", y.dim(&format!("{k:<14}")), v);
            row(&crate::tf!("версия", "version", "versão"), if st.version.is_empty() { "?" } else { &st.version });
            row(&crate::tf!("коммит", "commit", "commit"), &format!("{}{}", st.commit, if st.dirty { crate::tf!(" (с правками)", " (with local edits)", " (com alterações locais)") } else { String::new() }));
            row(&crate::tf!("источник", "source", "origem"), if st.repo.is_empty() { crate::update::REPO } else { &st.repo });
            row(&crate::tf!("канал", "channel", "canal"), &set.update_channel);
            row(&crate::tf!("подписи", "signatures", "assinaturas"), &set.update_verify);
            row(&crate::tf!("клон", "clone", "clonar"), &crate::update::clone_dir().display().to_string());
            row(&crate::tf!("части", "components", "componentes"), &st.components);
            println!();
            0
        }
        "log" => match std::fs::read_to_string(crate::update::log_path()) {
            Ok(t) => {
                print!("{t}");
                0
            }
            Err(_) => {
                println!("{}", crate::tf!("обновлений ещё не было", "no update yet", "ainda sem atualização"));
                0
            }
        },
        "need" => crate::need::cli(y, raw),
        "stamp" => {
            // установщик и tools/deploy.sh: `update stamp DIR [--components "core apps …"]`
            let all: Vec<String> = std::env::args().collect();
            let dir = args.get(1).map(std::path::PathBuf::from).unwrap_or_else(|| ".".into());
            let comp = all.iter().position(|a| a == "--components").and_then(|i| all.get(i + 1)).cloned().unwrap_or_default();
            match crate::update::stamp(&dir, &comp) {
                Ok(()) => 0,
                Err(e) => {
                    eprintln!("{e}");
                    1
                }
            }
        }
        _ => {
            help_update(y);
            2
        }
    }
}

/// `yami uninstall [--user] [--dry-run] [--yes] [--force]`
fn uninstall(y: &Sty, args: &[&str]) -> i32 {
    let dry = args.contains(&"--dry-run");
    let yes = args.contains(&"--yes") || args.contains(&"-y");
    let user_only = args.contains(&"--user");
    let force = args.contains(&"--force");
    if !force && crate::lock::was_locked() {
        eprintln!(" {} {}", y.warn("!"), crate::tf!("экран заблокирован — не удаляю (yami uninstall --force)", "screen is locked: refusing to uninstall (yami uninstall --force)", "a tela está bloqueada: sem desinstalar (yami uninstall --force)"));
        return 3;
    }
    if !crate::update::enabled() {
        println!(" {} {}", y.warn("!"), crate::tf!("yami поставлен пакетным менеджером — удаляй бинари через него (pacman/dnf/apt/Nix).", "yami is managed by your package manager: remove its packages through it (pacman/dnf/apt/Nix).", "o yami é gerenciado pelo seu gerenciador de pacotes: remova os pacotes por ele (pacman/dnf/apt/Nix)."));
        if !user_only {
            println!("   {}", y.dim(&crate::tf!("чтобы убрать пользовательские конфиги и перекраску: yami uninstall --user", "to clean user configs and app restyling: yami uninstall --user", "para limpar configurações e temas do usuário: yami uninstall --user")));
            return 0;
        }
    } else {
        let script = crate::wizinst::source_dir().join("install.sh");
        if script.is_file() {
            let mut cmd = std::process::Command::new("bash");
            cmd.arg(&script).arg("--uninstall");
            if dry {
                cmd.arg("--dry-run");
            }
            if yes {
                cmd.arg("--yes");
            }
            if user_only {
                cmd.arg("--no-sudo");
            }
            if force {
                cmd.arg("--force");
            }
            return cmd.status().map(|s| s.code().unwrap_or(1)).unwrap_or(1);
        }
    }
    // встроенная очистка пользовательских файлов (когда install.sh уже удалён или пакетный --user)
    if dry {
        println!(" {} {}", y.acc("▪"), crate::tf!("--dry-run: отключение niri/Hyprland, откат перекраски (recolor --revert), очистка ~/.config/yami/{{niri,hypr}} и кэша", "--dry-run: disconnect niri/Hyprland, revert restyling (recolor --revert), clean ~/.config/yami/{{niri,hypr}} and cache", "--dry-run: desconectar niri/Hyprland, reverter temas (recolor --revert), limpar ~/.config/yami/{{niri,hypr}} e cache"));
        return 0;
    }
    if !yes {
        if !std::io::stdin().is_terminal() {
            eprintln!(" {} {}", y.bad("✕"), crate::tf!("нужен терминал или --yes", "a terminal or --yes is needed", "é necessário um terminal ou --yes"));
            return 2;
        }
        eprint!(" {} {} [y/N] ", y.warn("!"), crate::tf!("Убрать yami и его правки конфигов? Настройки в ~/.config/yami останутся.", "Remove yami and its config edits? Settings in ~/.config/yami stay.", "Remover o yami e suas edições de configuração? As configurações em ~/.config/yami ficam."));
        let mut ans = String::new();
        let _ = std::io::stdin().read_line(&mut ans);
        if !ans.trim().chars().next().is_some_and(|c| matches!(c.to_lowercase().next(), Some('y' | 'д' | 's'))) {
            println!(" {}", crate::tf!("отменено", "cancelled", "cancelado"));
            return 0;
        }
    }
    let Some(_lock) = crate::upinstall::lock() else {
        eprintln!("{}", crate::tf!("другая установка или обновление уже выполняется", "another install or update is in progress", "há outra instalação ou atualização em andamento"));
        return 1;
    };
    let _ = crate::niricfg::disconnect();
    let _ = crate::hyprcfg::disconnect();
    let _ = crate::recolor_apps::revert(&crate::recolor::Cx::new());
    let _ = crate::ipc::send("quit");
    let cfg = yami_px::paths::config_dir();
    let data = yami_px::paths::data_dir();
    let state = crate::config::state_dir();
    let cache = yami_px::paths::cache_dir().join("yami");
    let _ = std::fs::remove_dir_all(cfg.join("yami/niri"));
    let _ = std::fs::remove_dir_all(cfg.join("yami/hypr"));
    let _ = std::fs::remove_file(cfg.join("fontconfig/conf.d/50-yami-pixel.conf"));
    for name in ["niri-portals.conf", "hyprland-portals.conf", "sway-portals.conf"] {
        let p = cfg.join("xdg-desktop-portal").join(name);
        if std::fs::read_to_string(&p).ok().is_some_and(|t| t.starts_with("# yami:")) {
            let _ = std::fs::remove_file(&p);
        }
    }
    if crate::update::enabled() {
        let bin = yami_px::paths::home().join(".local/bin");
        for b in ["yami", "yami-shell", "yami-agents", "yami-files", "yami-view", "yami-play", "yami-shot", "yami-connect", "yami-setup"] {
            let _ = std::fs::remove_file(bin.join(b));
        }
        let _ = std::fs::remove_dir_all(data.join("yami/modules"));
        let _ = std::fs::remove_dir_all(data.join("yami/src"));
        let _ = std::fs::remove_dir_all(data.join("fonts/yami"));
        if let Ok(rd) = std::fs::read_dir(&cache) {
            for e in rd.flatten().filter(|e| !matches!(e.file_name().to_str(), Some("update.lock" | "niri-src"))) {
                let p = e.path();
                let _ = if p.is_dir() { std::fs::remove_dir_all(p) } else { std::fs::remove_file(p) };
            }
        }
        if let Ok(rd) = std::fs::read_dir(&state) {
            for e in rd.flatten() {
                let name = e.file_name();
                let keep = name == "counted"
                    || name == "login-dm"
                    || name.to_str().is_some_and(|n| n.starts_with("before-import-") && n.ends_with(".json"));
                if !keep {
                    let p = e.path();
                    let _ = if p.is_dir() { std::fs::remove_dir_all(p) } else { std::fs::remove_file(p) };
                }
            }
        }
    }
    println!(" {} {}", y.ok("✓"), crate::tf!("готово. настройки остались в {}", "done. settings are kept in {}", "concluído. as configurações ficam em {}", yami_px::paths::pretty(&cfg.join("yami"))));
    0
}

/// разбор команды; as_yami — вызвали как `yami` (без команды — справка, а не запуск шелла)
pub fn run(args: &[String], me: &str) -> i32 {
    // перекраска — отдельная работа: настройки разбирает сама, справка и цвета ей не нужны
    if args.first().map(String::as_str) == Some("recolor") {
        return crate::recolor::run(&args[1..]);
    }
    let set = Settings::load();
    crate::i18n::set(&set.lang);
    let y = Sty::new(&set);
    let a: Vec<&str> = args.iter().map(|s| s.as_str()).collect();
    // `… | head` не должен падать с паникой
    unsafe { libc::signal(libc::SIGPIPE, libc::SIG_DFL) };
    match a.first().copied() {
        None | Some("help") | Some("-h") | Some("--help") => {
            match a.get(1).copied() {
                Some("msg") => help_msg(&y),
                Some("open") => help_open(&y),
                Some("update") => help_update(&y),
                Some("config") | Some("binds") => {
                    let _ = crate::cli::config(&["help".to_string()]);
                }
                _ => help(&y, me),
            }
            0
        }
        Some("run") => {
            crate::app::run();
            0
        }
        // запись автозапуска из пакета (/etc/xdg/autostart): первый вход, когда конфиг niri шелл ещё
        // не запускает. Подключённый конфиг запускает его сам — в цикле, который переживёт падение
        Some("autostart") => {
            let started = match crate::comp::running() {
                crate::comp::Comp::Hyprland => crate::hyprcfg::status().connected,
                crate::comp::Comp::Niri => crate::niricfg::status().connected,
                // sway и прочие wlroots не подключаются одной строкой — автозапуск пакета должен запускать шелл
                crate::comp::Comp::Sway | crate::comp::Comp::Other => false,
            };
            if !started {
                crate::app::run();
            }
            0
        }
        Some("--version") | Some("-V") => {
            println!("yami-shell {}", env!("CARGO_PKG_VERSION"));
            0
        }
        Some("version") => version(&y),
        Some("msg") => {
            let cmd = a[1..].join(" ");
            if cmd.is_empty() {
                help_msg(&y);
                return 2;
            }
            if !msg_ok(&cmd) {
                eprintln!(" {} {}", y.bad("✕"), crate::tf!("шелл не знает такой команды: {} (yami help msg)", "the shell has no such command: {} (yami help msg)", "o shell não tem esse comando: {} (yami help msg)", cmd));
                return 2;
            }
            let rc = send(&y, &cmd);
            // проверка «жив ли шелл» (#27): ответ словом, а не тишиной
            if rc == 0 && cmd == "ping" {
                println!("pong");
            }
            rc
        }
        Some("open") => match a.get(1) {
            Some(w) => open(&y, w),
            None => {
                help_open(&y);
                2
            }
        },
        Some("restart") => restart(&y, a.contains(&"--force")),
        Some("status") => status(&y),
        Some("doctor") if a.get(1) == Some(&"games") => crate::gameboost::doctor(&y),
        Some("doctor") => crate::doctor::run(&y),
        Some("report") => crate::report::run(&y, &a[1..]),
        // первая настройка — окно самого шелла: язык, вид, бар, клавиши, niri, модули
        Some("setup") => send(&y, &a.get(1).map_or("welcome".to_string(), |s| format!("welcome {s}"))),
        // распознавание живёт в модуле yami-shot
        Some("ocr") => match std::process::Command::new("yami-shot").arg("ocr").args(&a[1..]).status() {
            Ok(s) => s.code().unwrap_or(1),
            Err(_) => {
                eprintln!(" {} {}", y.bad("✕"), crate::tf!("нужен модуль yami-shot", "the yami-shot module is needed", "o módulo yami-shot é necessário"));
                1
            }
        },
        Some("theme") => match a.get(1) {
            Some(&w @ ("export" | "import" | "save" | "list" | "apply" | "remove")) => crate::bundle::run(&y, &format!("theme-{w}"), &a[2..]),
            _ => crate::bundle::run(&y, "", &[]),
        },
        Some("templates") => crate::restyle::cli(&y, &a[1..]),
        Some("backup") => crate::backups::cli(&y, &a[1..]),
        Some("icons") => crate::iconsets::cli(&y, false, &a[1..]),
        Some("cursor") => crate::iconsets::cli(&y, true, &a[1..]),
        Some("export") => crate::bundle::run(&y, "export", &a[1..]),
        Some("import") => crate::bundle::run(&y, "import", &a[1..]),
        Some("clean") => crate::clean::run(&y, &a[1..]),
        Some("uninstall") => uninstall(&y, &a[1..]),
        Some("login") => crate::login::cli(&a[1..]),
        Some("palette") => palette(&y, &a[1..]),
        Some("wallpaper") => {
            // шелл живёт в другой папке: путь — абсолютный
            let p = a[1..].join(" ");
            let p = if p.is_empty() { p } else { std::fs::canonicalize(&p).map(|x| x.display().to_string()).unwrap_or(p) };
            send(&y, format!("wallpaper {p}").trim())
        }
        Some("update") => update(&y, &a[1..]),
        Some("shot") => crate::shot::run(&args[1..]),
        Some("config") => crate::cli::config(&args[1..]),
        Some("binds") => crate::cli::binds(&args[1..]),
        Some("niri") => crate::niricfg::cli(&y, &a[1..]),
        Some("hypr" | "hyprland") => crate::hyprcfg::cli(&y, &a[1..]),
        Some(c) => {
            eprintln!(" {} {}", y.bad("✕"), crate::tf!("нет такой команды: {} (yami help)", "no such command: {} (yami help)", "comando inexistente: {} (yami help)", c));
            2
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn msg_commands() {
        for ok in ["launcher", "popup cal", "popup media", "screenshot window 3", "screenshot", "settings keys", "wallpaper /a b.png", "wallpaper", "curtain on", "update-progress 1/3 x", "night", "launcher ?keys", "launcher /a b"] {
            assert!(super::msg_ok(ok), "{ok}");
        }
        for bad in ["cal", "popup foo", "screenshot win", "settings nope", "clipboard now", "curtain maybe", ""] {
            assert!(!super::msg_ok(bad), "{bad}");
        }
        // каждая команда, что вешается на клавиши, шеллу понятна
        for b in crate::keys::BINDS {
            if let Some(i) = b.act.find("\"msg\"") {
                let cmd: Vec<&str> = b.act[i + 5..].split('"').filter(|s| !s.trim().is_empty() && s.trim() != ";").collect();
                let cmd = cmd.join(" ");
                assert!(super::msg_ok(cmd.trim_end_matches(';').trim()), "{}: {cmd}", b.id);
            }
        }
    }
}
