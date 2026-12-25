//! The tray and notifications in the chosen language, with the same translation table as the
//! windows (port of src/main/lang.js and the parts of src/renderer/i18n-core.js it needs).

use std::collections::HashMap;
use std::sync::LazyLock;

use regex::Regex;

type Table = HashMap<String, HashMap<String, String>>;

static STRINGS: LazyLock<Table> = LazyLock::new(|| serde_json::from_str(include_str!(concat!(env!("OUT_DIR"), "/i18n.json"))).unwrap_or_default());

const LANGS: [&str; 7] = ["en", "es", "zh", "zh-TW", "he", "pt", "ru"];

/// i18n-core.js `resolveLanguage(setting, locale)`: "system" follows the Windows display language.
pub fn resolve_language(setting: &str, locale: &str) -> &'static str {
    if let Some(l) = LANGS.iter().find(|l| **l == setting) {
        return l;
    }
    let l = locale.to_lowercase();
    if l.starts_with("es") {
        "es"
    } else if l.starts_with("ru") {
        "ru"
    } else if l.strip_prefix("zh-").or(l.strip_prefix("zh_")).is_some_and(|r| ["tw", "hk", "mo", "hant"].iter().any(|t| r.starts_with(t))) {
        "zh-TW"
    } else if l.starts_with("zh") {
        "zh"
    } else if l.starts_with("he") || l.starts_with("iw") {
        "he"
    } else if l == "pt" || l.starts_with("pt-") || l.starts_with("pt_") {
        "pt"
    } else {
        "en"
    }
}

/// The Windows display language, like Electron's app.getLocale() and the window's page (e.g.
/// "en-US"). Not the region format (dates and numbers), which many set to another country's; that
/// one only when Windows can't say.
pub fn system_locale() -> String {
    #[cfg(windows)]
    {
        use windows::Win32::Globalization::{GetUserDefaultLocaleName, GetUserPreferredUILanguages, MAX_LOCALE_NAME, MUI_LANGUAGE_NAME};
        let (mut count, mut list, mut len) = (0u32, [0u16; 1024], 1024u32);
        let told = unsafe { GetUserPreferredUILanguages(MUI_LANGUAGE_NAME, &mut count, Some(windows::core::PWSTR(list.as_mut_ptr())), &mut len) };
        if told.is_ok() && count > 0 {
            if let Some(first) = first_language(&list) {
                return first;
            }
        }
        let mut buf = [0u16; MAX_LOCALE_NAME as usize];
        let n = unsafe { GetUserDefaultLocaleName(&mut buf) };
        if n > 1 {
            return String::from_utf16_lossy(&buf[..(n as usize - 1)]);
        }
    }
    String::new()
}

/// The first of Windows' list of languages, each ended by a zero.
fn first_language(list: &[u16]) -> Option<String> {
    let first: Vec<u16> = list.iter().copied().take_while(|c| *c != 0).collect();
    (!first.is_empty()).then(|| String::from_utf16_lossy(&first))
}

fn ru_plural<'a>(n: &str, one: &'a str, few: &'a str, many: &'a str) -> &'a str {
    let v: i64 = n.parse::<i64>().unwrap_or(0).abs();
    let mod100 = v % 100;
    if (11..=14).contains(&mod100) {
        return many;
    }
    match v % 10 {
        1 => one,
        2..=4 => few,
        _ => many,
    }
}

static CHARGING: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^Charging, (\d+)%$").unwrap());
static LOW: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^(.+) is at (\d+)%\. Time to charge\.$").unwrap());
static IS_CHARGING: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^(.+) is charging \((\d+)%\)\.$").unwrap());
static IS_CHARGED: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^(.+) is charged \((\d+)%\)\.$").unwrap());
static STALE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^(.+): last reading (\d+) days? ago\. The next one comes when Battery Hub can read it again\.$").unwrap()
});

/// The words only the Rust app says (the windows' table comes from the Electron app). In the order
/// es, zh, zh-TW, he, pt, ru.
const OWN: &[(&str, [&str; 6])] = &[
    ("Settings restored", ["Ajustes restaurados", "设置已恢复", "設定已還原", "ההגדרות שוחזרו", "Configurações restauradas", "Настройки восстановлены"]),
    (
        "The settings file was damaged, so Battery Hub went back to its last good copy.",
        [
            "El archivo de ajustes estaba dañado, así que Battery Hub volvió a su última copia buena.",
            "设置文件已损坏，Battery Hub 已恢复到上一份完好的副本。",
            "設定檔已損毀，Battery Hub 已還原到上一份完好的副本。",
            "קובץ ההגדרות נפגם, ולכן Battery Hub חזר לעותק התקין האחרון.",
            "O arquivo de configurações estava danificado, então o Battery Hub voltou à última cópia boa.",
            "Файл настроек был повреждён, поэтому Battery Hub вернулся к последней исправной копии.",
        ],
    ),
    (
        "Two Battery Hub apps are running",
        ["Hay dos apps de Battery Hub abiertas", "有两个 Battery Hub 应用正在运行", "有兩個 Battery Hub 應用程式正在執行", "שתי אפליקציות Battery Hub פועלות", "Há dois apps Battery Hub abertos", "Запущены два приложения Battery Hub"],
    ),
    (
        "Both read the same devices, which can make them stop answering. The other one stays installed if you close it.",
        [
            "Las dos leen los mismos dispositivos y eso puede hacer que dejen de responder. Si cierras la otra, seguirá instalada.",
            "它们会读取相同的设备，可能导致设备停止响应。关闭另一个应用后，它仍会保留在电脑上。",
            "它們會讀取相同的裝置，可能導致裝置停止回應。關閉另一個應用程式後，它仍會保留在電腦上。",
            "שתיהן קוראות את אותם מכשירים, וזה עלול לגרום להם להפסיק להגיב. אם תסגרו את השנייה, היא תישאר מותקנת.",
            "Os dois leem os mesmos dispositivos, o que pode fazer com que parem de responder. Se você fechar o outro, ele continua instalado.",
            "Оба читают одни и те же устройства, и те могут перестать отвечать. Если закрыть второе, оно останется установленным.",
        ],
    ),
    ("Close the other one", ["Cerrar la otra", "关闭另一个", "關閉另一個", "סגירת השנייה", "Fechar o outro", "Закрыть второе"]),
    ("Keep both", ["Mantener las dos", "两个都保留", "兩個都保留", "להשאיר את שתיהן", "Manter os dois", "Оставить оба"]),
    ("Update ready", ["Actualización lista", "更新已就绪", "更新已就緒", "העדכון מוכן", "Atualização pronta", "Обновление готово"]),
    (
        "A new version of Battery Hub is downloaded. It is installed when you quit the app, or now.",
        [
            "Hay una nueva versión de Battery Hub descargada. Se instala al salir de la app, o ahora.",
            "新版本的 Battery Hub 已下载。退出应用时会自动安装，也可以立即安装。",
            "新版本的 Battery Hub 已下載。結束應用程式時會自動安裝，也可以立即安裝。",
            "גרסה חדשה של Battery Hub הורדה. היא תותקן כשיוצאים מהאפליקציה, או עכשיו.",
            "Uma nova versão do Battery Hub foi baixada. Ela é instalada ao sair do app, ou agora.",
            "Новая версия Battery Hub загружена. Она установится при выходе из приложения или сейчас.",
        ],
    ),
    ("Settings start over", ["Los ajustes empiezan de cero", "设置已重新开始", "設定已重新開始", "ההגדרות מתחילות מחדש", "As configurações recomeçam", "Настройки начаты заново"]),
    (
        "The settings file was damaged and there was no good copy. Your devices need to be added again.",
        [
            "El archivo de ajustes estaba dañado y no había una copia buena. Hay que volver a añadir los dispositivos.",
            "设置文件已损坏，且没有完好的副本。需要重新添加设备。",
            "設定檔已損毀，且沒有完好的副本。需要重新新增裝置。",
            "קובץ ההגדרות נפגם ולא היה עותק תקין. צריך להוסיף את המכשירים מחדש.",
            "O arquivo de configurações estava danificado e não havia uma cópia boa. É preciso adicionar os dispositivos de novo.",
            "Файл настроек был повреждён, а исправной копии не было. Устройства нужно добавить заново.",
        ],
    ),
];

fn own(text: &str, lang: &str) -> Option<String> {
    let i = ["es", "zh", "zh-TW", "he", "pt", "ru"].iter().position(|l| *l == lang)?;
    OWN.iter().find(|(en, _)| *en == text).map(|(_, words)| words[i].to_string())
}

/// i18n-core.js PATTERNS and RU_PATTERNS for the text the tray and notifications write.
fn pattern(text: &str, lang: &str) -> Option<String> {
    if let Some(m) = CHARGING.captures(text) {
        return Some(match lang {
            "es" => format!("Cargando, {}%", &m[1]),
            "zh" => format!("充电中，{}%", &m[1]),
            "zh-TW" => format!("充電中，{}%", &m[1]),
            "he" => format!("בטעינה, {}%", &m[1]),
            "pt" => format!("Carregando, {}%", &m[1]),
            "ru" => format!("Заряжается, {}%", &m[1]),
            _ => return None,
        });
    }
    if let Some(m) = LOW.captures(text) {
        return Some(match lang {
            "es" => format!("{} está al {}%. Hora de cargarlo.", &m[1], &m[2]),
            "zh" => format!("{} 电量为 {}%，该充电了。", &m[1], &m[2]),
            "zh-TW" => format!("{} 電量為 {}%，該充電了。", &m[1], &m[2]),
            "he" => format!("{} ב-{}%. הגיע הזמן לטעון.", &m[1], &m[2]),
            "pt" => format!("{} está com {}%. Hora de carregar.", &m[1], &m[2]),
            "ru" => format!("Устройство «{}»: заряд {}%. Пора заряжать.", &m[1], &m[2]),
            _ => return None,
        });
    }
    if let Some(m) = IS_CHARGING.captures(text) {
        return Some(match lang {
            "es" => format!("{} se está cargando ({}%).", &m[1], &m[2]),
            "zh" => format!("{} 正在充电（{}%）。", &m[1], &m[2]),
            "zh-TW" => format!("{} 正在充電（{}%）。", &m[1], &m[2]),
            "he" => format!("{} בטעינה ({}%).", &m[1], &m[2]),
            "pt" => format!("Carregando: {} ({}%).", &m[1], &m[2]),
            "ru" => format!("Устройство «{}» заряжается ({}%).", &m[1], &m[2]),
            _ => return None,
        });
    }
    if let Some(m) = IS_CHARGED.captures(text) {
        return Some(match lang {
            "es" => format!("{} está cargado ({}%).", &m[1], &m[2]),
            "zh" => format!("{} 已充满（{}%）。", &m[1], &m[2]),
            "zh-TW" => format!("{} 已充滿（{}%）。", &m[1], &m[2]),
            "he" => format!("{} טעון ({}%).", &m[1], &m[2]),
            "pt" => format!("Carga completa: {} ({}%).", &m[1], &m[2]),
            "ru" => format!("Устройство «{}» заряжено ({}%).", &m[1], &m[2]),
            _ => return None,
        });
    }
    if let Some(m) = STALE.captures(text) {
        return Some(match lang {
            "es" => format!(
                "{}: última lectura hace {} {}. La próxima llegará cuando Battery Hub pueda volver a leerlo.",
                &m[1],
                &m[2],
                if &m[2] == "1" { "día" } else { "días" }
            ),
            "zh" => format!("{}：上次读数在 {} 天前。Battery Hub 再次读到该设备时会更新。", &m[1], &m[2]),
            "zh-TW" => format!("{}：上次讀取在 {} 天前。Battery Hub 再次讀取該裝置時會更新。", &m[1], &m[2]),
            "he" => format!(
                "{}: הקריאה האחרונה הייתה לפני {}. הבאה תגיע כש-Battery Hub יוכל לקרוא אותו שוב.",
                &m[1],
                if &m[2] == "1" { "יום".to_string() } else { format!("{} ימים", &m[2]) }
            ),
            "pt" => format!(
                "{}: última leitura há {} {}. A próxima virá quando o Battery Hub conseguir lê-lo de novo.",
                &m[1],
                &m[2],
                if &m[2] == "1" { "dia" } else { "dias" }
            ),
            "ru" => format!(
                "Устройство «{}»: последние данные получены {} {} назад. Новые появятся, когда Battery Hub снова сможет их прочитать.",
                &m[1],
                &m[2],
                ru_plural(&m[2], "день", "дня", "дней")
            ),
            _ => return None,
        });
    }
    None
}

/// i18n-core.js `bhTranslate(text, lang)`: an exact match in the table first, then the patterns;
/// anything unknown comes back unchanged.
pub fn translate(text: &str, lang: &str) -> String {
    if lang == "en" {
        return text.to_string();
    }
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return text.to_string();
    }
    let Some(table) = STRINGS.get(lang) else { return text.to_string() };
    let normalized = trimmed.split_whitespace().collect::<Vec<_>>().join(" ");
    let out = table
        .get(trimmed)
        .cloned()
        .or_else(|| if normalized != trimmed { table.get(&normalized).cloned() } else { None })
        .or_else(|| own(&normalized, lang))
        .or_else(|| pattern(&normalized, lang));
    match out {
        Some(out) => {
            let at = text.find(trimmed).unwrap_or(0);
            format!("{}{}{}", &text[..at], out, &text[at + trimmed.len()..])
        }
        None => text.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn translates_like_the_windows() {
        assert!(STRINGS.contains_key("ru"));
        assert_eq!(resolve_language("system", "pt-BR"), "pt");
        assert_eq!(resolve_language("he", "en-US"), "he");
        // Traditional Chinese (#622): Taiwan, Hong Kong and Macau, or its script; the rest is Simplified.
        for locale in ["zh-TW", "zh-Hant", "zh-Hant-TW", "zh_TW", "zh-HK", "zh-MO"] {
            assert_eq!(resolve_language("system", locale), "zh-TW", "{locale}");
        }
        for locale in ["zh-CN", "zh-SG", "zh-Hans-HK", "zh"] {
            assert_eq!(resolve_language("system", locale), "zh", "{locale}");
        }
        assert_eq!(resolve_language("zh-TW", "en-US"), "zh-TW");
        assert_eq!(translate("Settings", "zh-TW"), "設定");
        assert_eq!(translate("Charging, 45%", "zh-TW"), "充電中，45%");
        assert_eq!(translate("Charging, 45%", "es"), "Cargando, 45%");
        assert_eq!(translate("Mouse is at 9%. Time to charge.", "ru"), "Устройство «Mouse»: заряд 9%. Пора заряжать.");
        assert_eq!(translate("Something new", "es"), "Something new");
        assert_eq!(translate("Charging, 45%", "en"), "Charging, 45%");
        assert_ne!(translate("Open Battery Hub", "es"), "Open Battery Hub");
        assert_eq!(translate("Settings restored", "he"), "ההגדרות שוחזרו");
    }

    #[test]
    fn the_first_display_language_counts() {
        let list: Vec<u16> = "he-IL\0en-US\0\0".encode_utf16().collect();
        assert_eq!(first_language(&list).as_deref(), Some("he-IL"));
        assert_eq!(first_language(&[0, 0]), None);
        assert!(!system_locale().is_empty());
    }

    /// What the Rust app itself says is translated, buttons included.
    #[test]
    fn the_old_reading_alert_is_translated() {
        let text = hub_core::notifier::alert_stale("Mouse", 3).body;
        for lang in ["es", "zh", "zh-TW", "he", "pt", "ru"] {
            let said = translate(&text, lang);
            assert!(said != text && said.contains("Mouse") && said.contains('3'), "{lang}: {said}");
        }
    }

    #[test]
    fn the_rust_apps_own_words_are_translated() {
        for text in [
            crate::electron::TITLE, crate::electron::BODY, crate::electron::CLOSE, crate::electron::KEEP,
            crate::updater::READY_TITLE, crate::updater::READY_BODY, crate::updater::INSTALL,
            crate::STARTUP_OFF_TITLE, crate::STARTUP_OFF_BODY, crate::STARTUP_OPEN,
        ] {
            for lang in ["es", "zh", "zh-TW", "he", "pt", "ru"] {
                assert_ne!(translate(text, lang), text, "{lang}: {text}");
            }
        }
    }
}
