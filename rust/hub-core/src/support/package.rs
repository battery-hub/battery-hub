//! Tests an installed copy against a list of hashes written when it was built, so a damaged or
//! altered install can be told apart from a bug. This finds corruption; it is not a security
//! check, because the list ships in the same folder as the files it describes. Port of
//! src/main/package-check.js.
//!
//! The Rust app is one .exe: its install folder is the .exe's folder, and it counts as packaged
//! when a [`MANIFEST`] sits there (the installer step writes it with [`write_manifest`]).

use std::fs;
use std::path::{Path, PathBuf};

use serde_json::{Map, Value};

use super::js::cmp_utf16;
use super::sha256::{sha256_hex, Sha256};

pub const MANIFEST: &str = "package-manifest.json";

/// Every file under `root`, as `/`-separated paths relative to it, except the manifest at the
/// top (one with the same name deeper down is listed). Directory order, as `readdir` gives it.
/// A link counts as a file, as `Dirent.isDirectory()` is false for it.
fn list_files(root: &Path, folder: &str) -> Result<Vec<String>, String> {
    let dir = if folder.is_empty() { root.to_path_buf() } else { root.join(folder) };
    let entries = fs::read_dir(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let mut found = Vec::new();
    for entry in entries {
        let entry = entry.map_err(|e| e.to_string())?;
        let name = entry.file_name().to_string_lossy().into_owned();
        let relative = if folder.is_empty() { name } else { format!("{folder}/{name}") };
        let is_dir = entry.file_type().map(|t| t.is_dir()).map_err(|e| e.to_string())?;
        if is_dir {
            found.extend(list_files(root, &relative)?);
        } else if relative != MANIFEST {
            found.push(relative);
        }
    }
    Ok(found)
}

/// `path.join(root, name)` for a name read from the manifest: joined as text, so a name that
/// is itself absolute fails to open (and counts as missing) instead of pointing elsewhere.
fn file_at(root: &Path, name: &str) -> PathBuf {
    let mut joined = root.as_os_str().to_owned();
    joined.push("/");
    joined.push(name);
    PathBuf::from(joined)
}

fn hash_file(file: &Path) -> std::io::Result<String> {
    use std::io::Read;
    let mut f = fs::File::open(file)?;
    let mut hash = Sha256::default();
    let mut buf = vec![0u8; 1 << 16];
    loop {
        let n = f.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hash.update(&buf[..n]);
    }
    Ok(hash.hex())
}

/// One short value that stands for the whole package, for comparing two installs.
pub fn fingerprint(files: &[(String, String)]) -> String {
    let mut sorted: Vec<&(String, String)> = files.iter().collect();
    sorted.sort_by(|a, b| cmp_utf16(&a.0, &b.0));
    let lines = sorted.iter().map(|(name, hash)| format!("{name} {hash}")).collect::<Vec<_>>().join("\n");
    sha256_hex(lines.as_bytes())[..16].to_string()
}

/// Write the manifest for everything under `root`, for the installer step. Returns how many
/// files it lists. The file is `JSON.stringify({ version, files })`, names in sorted order.
pub fn write_manifest(root: &Path, version: &str) -> Result<usize, String> {
    let mut names = list_files(root, "")?;
    names.sort_by(|a, b| cmp_utf16(a, b));
    let mut files = Map::new();
    for name in names {
        let hash = hash_file(&root.join(&name)).map_err(|e| format!("{name}: {e}"))?;
        files.insert(name, Value::String(hash));
    }
    let count = files.len();
    let mut doc = Map::new();
    doc.insert("version".into(), Value::String(version.to_string()));
    doc.insert("files".into(), Value::Object(files));
    let text = serde_json::to_string(&Value::Object(doc)).map_err(|e| e.to_string())?;
    fs::write(root.join(MANIFEST), text).map_err(|e| e.to_string())?;
    Ok(count)
}

/// What [`verify`] found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Verified {
    pub total: usize,
    pub missing: Vec<String>,
    pub changed: Vec<String>,
    pub fingerprint: String,
}

/// `{ total, missing: [names], changed: [names], fingerprint }`, or `None` if there is no list to
/// test (no manifest, one that isn't JSON, or one without `files`).
pub fn verify(root: &Path) -> Option<Verified> {
    let text = fs::read(root.join(MANIFEST)).ok()?;
    let doc: Value = serde_json::from_slice(&text).ok()?;
    let expected = entries(doc.get("files")?)?;
    let mut missing = Vec::new();
    let mut changed = Vec::new();
    let mut actual: Vec<(String, String)> = Vec::new();
    for (name, hash) in &expected {
        match hash_file(&file_at(root, name)) {
            Ok(h) => {
                if hash.as_str() != Some(h.as_str()) {
                    changed.push(name.clone());
                }
                match actual.iter_mut().find(|(n, _)| n == name) {
                    Some(slot) => slot.1 = h,
                    None => actual.push((name.clone(), h)),
                }
            }
            Err(_) => missing.push(name.clone()),
        }
    }
    Some(Verified { total: expected.len(), missing, changed, fingerprint: fingerprint(&actual) })
}

/// JS `Object.entries(files)`: an object's entries, an array's or a string's by index, nothing
/// for a number or a boolean. `None` where JS throws (`null`).
fn entries(files: &Value) -> Option<Vec<(String, Value)>> {
    match files {
        Value::Null => None,
        Value::Object(m) => Some(m.iter().map(|(k, v)| (k.clone(), v.clone())).collect()),
        Value::Array(a) => Some(a.iter().enumerate().map(|(i, v)| (i.to_string(), v.clone())).collect()),
        Value::String(s) => Some(
            s.encode_utf16()
                .enumerate()
                .map(|(i, u)| (i.to_string(), Value::String(String::from_utf16_lossy(&[u]))))
                .collect(),
        ),
        Value::Bool(_) | Value::Number(_) => Some(Vec::new()),
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// A package with `package.json` = "{}" and `src/main.js` = "one", in its own folder under the
    /// system temp folder (diagnostics.test.js tempPackage).
    pub fn temp_package() -> TempDir {
        let dir = TempDir::new("bh-package");
        fs::create_dir(dir.0.join("src")).unwrap();
        fs::write(dir.0.join("package.json"), "{}").unwrap();
        fs::write(dir.0.join("src").join("main.js"), "one").unwrap();
        dir
    }

    /// A folder removed when dropped.
    pub struct TempDir(pub PathBuf);

    impl TempDir {
        pub fn new(prefix: &str) -> TempDir {
            use std::sync::atomic::{AtomicU32, Ordering};
            static NEXT: AtomicU32 = AtomicU32::new(0);
            let n = NEXT.fetch_add(1, Ordering::SeqCst);
            let dir = std::env::temp_dir().join(format!("{prefix}-{}-{n}-{}", std::process::id(), crate::notifier::now_ms()));
            fs::create_dir_all(&dir).unwrap();
            TempDir(dir)
        }

        pub fn path(&self) -> &Path {
            &self.0
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn a_healthy_package_passes() {
        let root = temp_package();
        assert_eq!(write_manifest(root.path(), "1.0.0").unwrap(), 2);
        let result = verify(root.path()).unwrap();
        assert_eq!((result.total, result.missing.len(), result.changed.len()), (2, 0, 0));
        assert_eq!(result.fingerprint.len(), 16);
        // node: sha256 of "package.json <sha of {}>\nsrc/main.js <sha of one>", first 16 digits
        assert_eq!(result.fingerprint, "5edd944934dd1738");
    }

    #[test]
    fn the_manifest_is_what_package_check_js_writes() {
        let root = temp_package();
        write_manifest(root.path(), "1.0.0").unwrap();
        let text = fs::read_to_string(root.path().join(MANIFEST)).unwrap();
        assert_eq!(
            text,
            r#"{"version":"1.0.0","files":{"package.json":"44136fa355b3678a1146ad16f7e8649e94fb4fc21fe77e8310c060f61caaff8a","src/main.js":"7692c3ad3540bb803c020b3aee66cd8887123234ea0c6e7143c0add73ff431ed"}}"#
        );
        // Writing it again doesn't list the manifest itself.
        assert_eq!(write_manifest(root.path(), "1.0.0").unwrap(), 2);
    }

    #[test]
    fn a_changed_file_and_a_missing_file_are_both_found() {
        let root = temp_package();
        write_manifest(root.path(), "1.0.0").unwrap();
        fs::write(root.path().join("src").join("main.js"), "two").unwrap();
        fs::remove_file(root.path().join("package.json")).unwrap();
        let result = verify(root.path()).unwrap();
        assert_eq!(result.changed, vec!["src/main.js"]);
        assert_eq!(result.missing, vec!["package.json"]);
    }

    #[test]
    fn a_changed_package_gives_a_different_fingerprint() {
        let root = temp_package();
        write_manifest(root.path(), "1.0.0").unwrap();
        let before = verify(root.path()).unwrap().fingerprint;
        fs::write(root.path().join("src").join("main.js"), "two").unwrap();
        assert_ne!(verify(root.path()).unwrap().fingerprint, before);
    }

    #[test]
    fn a_damaged_file_list_counts_as_no_list_not_as_a_crash() {
        let root = temp_package();
        fs::write(root.path().join(MANIFEST), "{}").unwrap();
        assert_eq!(verify(root.path()), None);
        fs::write(root.path().join(MANIFEST), r#"{"version":"1.0.0","fil"#).unwrap();
        assert_eq!(verify(root.path()), None);
        assert_eq!(verify(&root.path().join("nowhere")), None);
    }

    #[test]
    fn a_name_in_the_list_cannot_point_outside_the_folder() {
        let root = temp_package();
        let elsewhere = temp_package();
        let outside = elsewhere.path().join("package.json").to_string_lossy().into_owned();
        let doc = serde_json::json!({ "version": "1", "files": { outside.clone(): "x" } });
        fs::write(root.path().join(MANIFEST), doc.to_string()).unwrap();
        assert_eq!(verify(root.path()).unwrap().missing, vec![outside]);
    }
}
