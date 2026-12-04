// 1. Embeds the Electron app's pre-rendered tray pictures (assets/tray/*.png, and the dark-ink set
//    for a light taskbar in assets/tray-light) into the binary, so the Rust app shows exactly the
//    same icons and needs no files beside the .exe.
// 2. Turns the dashboard's translation table (src/renderer/i18n-strings.js, BH_STRINGS) into JSON
//    for the tray and notifications, so both use one table.
use std::fmt::Write as _;
use std::path::{Path, PathBuf};

// "" is the plain battery; the rest are hub_core::icons::TRAY_KINDS.
const KINDS: [&str; 10] = ["", "mouse-", "keyboard-", "headset-", "controller-", "mic-", "speaker-", "camera-", "pen-", "plug-"];
const MOODS: [&str; 4] = ["full", "charge", "low", "sleep"];

fn main() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..").canonicalize().expect("repo root");
    let out = PathBuf::from(std::env::var("OUT_DIR").unwrap());
    tray_images(&root.join("assets/tray"), &root.join("assets/tray-light"), &out);
    i18n(&root.join("src/renderer/i18n-strings.js"), &out);
    println!("cargo:rerun-if-changed=../../assets/tray");
    println!("cargo:rerun-if-changed=../../assets/tray-light");
    println!("cargo:rerun-if-changed=../../src/renderer/i18n-strings.js");
    tauri_build::build()
}

fn tray_images(tray_dir: &Path, light_dir: &Path, out: &Path) {
    let mut glyphs: Vec<String> = Vec::new();
    for kind in KINDS {
        let mut names: Vec<String> = (0..=100).step_by(5).map(|n| n.to_string()).collect();
        names.push("charging".into());
        names.push("offline".into());
        glyphs.extend(names.into_iter().map(|n| format!("tray-{kind}{n}.png")));
    }
    // the list-mode faces; the @2x pictures are what a 32 px tray slot shows sharply. They are
    // coloured and read on both taskbars, so they have no dark-ink twin.
    let mut files = glyphs.clone();
    files.extend(MOODS.iter().map(|m| format!("mood-{m}@2x.png")));
    let mut code = String::new();
    for (name, dir, list) in [("tray_png", tray_dir, &files), ("tray_light_png", light_dir, &glyphs)] {
        writeln!(code, "pub fn {name}(file: &str) -> Option<&'static [u8]> {{\n    match file {{").unwrap();
        for file in list {
            let path = dir.join(file);
            assert!(path.exists(), "missing {}", path.display());
            writeln!(code, "        {file:?} => Some(include_bytes!({:?})),", path.display().to_string()).unwrap();
        }
        code.push_str("        _ => None,\n    }\n}\n");
    }
    std::fs::write(out.join("tray_images.rs"), code).unwrap();
}

// ---- a small reader for the JS object literal `const BH_STRINGS = { lang: { 'en': 'xx', ... } }` ----

fn i18n(file: &Path, out: &Path) {
    let text = std::fs::read_to_string(file).expect("i18n-strings.js");
    let start = text.find("const BH_STRINGS = {").expect("BH_STRINGS") + "const BH_STRINGS = ".len();
    let mut p = Parser { s: text[start..].chars().collect(), i: 0 };
    let table = p.object_of(|p| p.object_of(|p| p.string()));
    std::fs::write(out.join("i18n.json"), serde_json::to_string(&table).unwrap()).unwrap();
}

struct Parser {
    s: Vec<char>,
    i: usize,
}

impl Parser {
    fn peek(&mut self) -> char {
        self.skip();
        self.s.get(self.i).copied().unwrap_or('\0')
    }

    fn skip(&mut self) {
        loop {
            while self.s.get(self.i).is_some_and(|c| c.is_whitespace()) {
                self.i += 1;
            }
            if self.s.get(self.i) == Some(&'/') && self.s.get(self.i + 1) == Some(&'/') {
                while self.s.get(self.i).is_some_and(|c| *c != '\n') {
                    self.i += 1;
                }
            } else if self.s.get(self.i) == Some(&'/') && self.s.get(self.i + 1) == Some(&'*') {
                self.i += 2;
                while self.i + 1 < self.s.len() && !(self.s[self.i] == '*' && self.s[self.i + 1] == '/') {
                    self.i += 1;
                }
                self.i += 2;
            } else {
                return;
            }
        }
    }

    fn expect(&mut self, c: char) {
        assert_eq!(self.peek(), c, "i18n-strings.js: expected {c:?} at {}", self.i);
        self.i += 1;
    }

    /// `{ key: value, ... }` with identifier or string keys and an optional trailing comma.
    fn object_of<T>(&mut self, mut value: impl FnMut(&mut Parser) -> T) -> serde_json::Map<String, serde_json::Value>
    where
        T: Into<serde_json::Value>,
    {
        let mut map = serde_json::Map::new();
        self.expect('{');
        loop {
            if self.peek() == '}' {
                self.i += 1;
                return map;
            }
            let key = if matches!(self.peek(), '\'' | '"' | '`') { self.string() } else { self.ident() };
            self.expect(':');
            let v = value(self);
            map.insert(key, v.into());
            if self.peek() == ',' {
                self.i += 1;
            }
        }
    }

    fn ident(&mut self) -> String {
        self.skip();
        let start = self.i;
        while self.s.get(self.i).is_some_and(|c| c.is_alphanumeric() || *c == '_' || *c == '$') {
            self.i += 1;
        }
        assert!(self.i > start, "i18n-strings.js: expected a key at {}", self.i);
        self.s[start..self.i].iter().collect()
    }

    /// A JS string literal ('..', "..", or `..` without ${}), with its escapes.
    fn string(&mut self) -> String {
        let quote = self.peek();
        assert!(matches!(quote, '\'' | '"' | '`'), "i18n-strings.js: expected a string at {}", self.i);
        self.i += 1;
        let mut out = String::new();
        loop {
            let c = self.s[self.i];
            self.i += 1;
            if c == quote {
                // 'a' + 'b' concatenation
                if self.peek() == '+' {
                    self.i += 1;
                    out.push_str(&self.string());
                }
                return out;
            }
            if c != '\\' {
                out.push(c);
                continue;
            }
            let e = self.s[self.i];
            self.i += 1;
            match e {
                'n' => out.push('\n'),
                't' => out.push('\t'),
                'r' => out.push('\r'),
                'b' => out.push('\u{8}'),
                'f' => out.push('\u{c}'),
                'v' => out.push('\u{b}'),
                '0' => out.push('\0'),
                '\n' => {}
                'x' => {
                    let hex: String = self.s[self.i..self.i + 2].iter().collect();
                    self.i += 2;
                    out.push(char::from_u32(u32::from_str_radix(&hex, 16).unwrap()).unwrap());
                }
                'u' => {
                    let code = if self.s[self.i] == '{' {
                        let end = self.s[self.i..].iter().position(|c| *c == '}').unwrap() + self.i;
                        let hex: String = self.s[self.i + 1..end].iter().collect();
                        self.i = end + 1;
                        u32::from_str_radix(&hex, 16).unwrap()
                    } else {
                        let hex: String = self.s[self.i..self.i + 4].iter().collect();
                        self.i += 4;
                        u32::from_str_radix(&hex, 16).unwrap()
                    };
                    // a surrogate pair written as two \u escapes
                    if (0xd800..0xdc00).contains(&code) && self.s.get(self.i) == Some(&'\\') && self.s.get(self.i + 1) == Some(&'u') {
                        let hex: String = self.s[self.i + 2..self.i + 6].iter().collect();
                        let low = u32::from_str_radix(&hex, 16).unwrap();
                        self.i += 6;
                        out.push(char::from_u32(0x10000 + ((code - 0xd800) << 10) + (low - 0xdc00)).unwrap());
                    } else {
                        out.push(char::from_u32(code).unwrap_or('\u{fffd}'));
                    }
                }
                other => out.push(other),
            }
        }
    }
}
