//! The tray and notifications in the chosen language, with the same translation table as the
//! windows (port of src/main/lang.js and the parts of src/renderer/i18n-core.js it needs).

use std::collections::HashMap;
use std::sync::LazyLock;

use regex::Regex;

type Table = HashMap<String, HashMap<String, String>>;

static STRINGS: LazyLock<Table> = LazyLock::new(|| serde_json::from_str(include_str!(concat!(env!("OUT_DIR"), "/i18n.json"))).unwrap_or_default());

const LANGS: [&str; 6] = ["en", "es", "zh", "he", "pt", "ru"];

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

/// The Windows display language, like Electron's app.getLocale() (e.g. "en-US").
pub fn system_locale() -> String {
    #[cfg(windows)]
    {
        use windows::Win32::Globalization::{GetUserDefaultLocaleName, MAX_LOCALE_NAME};
        let mut buf = [0u16; MAX_LOCALE_NAME as usize];
        let n = unsafe { GetUserDefaultLocaleName(&mut buf) };
        if n > 1 {
            return String::from_utf16_lossy(&buf[..(n as usize - 1)]);
        }
    }
    String::new()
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
    Regex::new(r"^(.+): last reading (\d+) days? ago\. Connect it in a way Battery Hub can read, like Bluetooth, to update it\.$").unwrap()
});

/// The words only the Rust app says (the windows' table comes from the Electron app). In the order
/// es, zh, he, pt, ru.
const OWN: &[(&str, [&str; 5])] = &[
    ("Settings restored", ["Ajustes restaurados", "设置已恢复", "ההגדרות שוחזרו", "Configurações restauradas", "Настройки восстановлены"]),
    (
        "The settings file was damaged, so Battery Hub went back to its last good copy.",
        [
            "El archivo de ajustes estaba dañado, así que Battery Hub volvió a su última copia buena.",
            "设置文件已损坏，Battery Hub 已恢复到上一份完好的副本。",
            "קובץ ההגדרות נפגם, ולכן Battery Hub חזר לעותק התקין האחרון.",
            "O arquivo de configurações estava danificado, então o Battery Hub voltou à última cópia boa.",
            "Файл настроек был повреждён, поэтому Battery Hub вернулся к последней исправной копии.",
        ],
    ),
    ("Settings start over", ["Los ajustes empiezan de cero", "设置已重新开始", "ההגדרות מתחילות מחדש", "As configurações recomeçam", "Настройки начаты заново"]),
    (
        "The settings file was damaged and there was no good copy. Your devices need to be added again.",
        [
            "El archivo de ajustes estaba dañado y no había una copia buena. Hay que volver a añadir los dispositivos.",
            "设置文件已损坏，且没有完好的副本。需要重新添加设备。",
            "קובץ ההגדרות נפגם ולא היה עותק תקין. צריך להוסיף את המכשירים מחדש.",
            "O arquivo de configurações estava danificado e não havia uma cópia boa. É preciso adicionar os dispositivos de novo.",
            "Файл настроек был повреждён, а исправной копии не было. Устройства нужно добавить заново.",
        ],
    ),
];

fn own(text: &str, lang: &str) -> Option<String> {
    let i = ["es", "zh", "he", "pt", "ru"].iter().position(|l| *l == lang)?;
    OWN.iter().find(|(en, _)| *en == text).map(|(_, words)| words[i].to_string())
}

/// i18n-core.js PATTERNS and RU_PATTERNS for the text the tray and notifications write.
fn pattern(text: &str, lang: &str) -> Option<String> {
    if let Some(m) = CHARGING.captures(text) {
        return Some(match lang {
            "es" => format!("Cargando, {}%", &m[1]),
            "zh" => format!("充电中，{}%", &m[1]),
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
            "he" => format!("{} טעון ({}%).", &m[1], &m[2]),
            "pt" => format!("Carga completa: {} ({}%).", &m[1], &m[2]),
            "ru" => format!("Устройство «{}» заряжено ({}%).", &m[1], &m[2]),
            _ => return None,
        });
    }
    if let Some(m) = STALE.captures(text) {
        return Some(match lang {
            "pt" => format!(
                "{}: última leitura há {} {}. Conecte-o de um jeito que o Battery Hub consiga ler, como o Bluetooth, para atualizar.",
                &m[1],
                &m[2],
                if &m[2] == "1" { "dia" } else { "dias" }
            ),
            "ru" => format!(
                "Устройство «{}»: последние данные получены {} {} назад. Подключите его так, чтобы Battery Hub мог прочитать заряд, например по Bluetooth.",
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
        assert_eq!(translate("Charging, 45%", "es"), "Cargando, 45%");
        assert_eq!(translate("Mouse is at 9%. Time to charge.", "ru"), "Устройство «Mouse»: заряд 9%. Пора заряжать.");
        assert_eq!(translate("Something new", "es"), "Something new");
        assert_eq!(translate("Charging, 45%", "en"), "Charging, 45%");
        assert_ne!(translate("Open Battery Hub", "es"), "Open Battery Hub");
        assert_eq!(translate("Settings restored", "he"), "ההגדרות שוחזרו");
    }
}
