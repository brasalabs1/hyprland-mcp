use super::*;
use std::{
    collections::{BTreeMap, HashSet},
    os::unix::fs::{MetadataExt, OpenOptionsExt},
    path::{Path, PathBuf},
    time::Instant,
};

#[derive(Debug)]
struct App {
    id: String,
    path: PathBuf,
    name: String,
    categories: Vec<String>,
    startup_class: Option<String>,
    identity: (u64, u64, i64, i64, u64),
}
fn safe_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 256
        && id.ends_with(".desktop")
        && !id.starts_with('-')
        && !id.contains("..")
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"._+-".contains(&b))
}
fn desktop_fields(contents: &str) -> BTreeMap<&str, &str> {
    let mut data = BTreeMap::new();
    let mut section = false;
    for line in contents.lines() {
        let line = line.trim();
        if line.starts_with('[') {
            section = line == "[Desktop Entry]";
            continue;
        }
        if !section || line.starts_with('#') {
            continue;
        }
        if let Some((k, v)) = line.split_once('=') {
            data.entry(k.trim()).or_insert(v.trim());
        }
    }
    data
}
fn desktop_dirs() -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    if let Some(x) = std::env::var_os("XDG_DATA_HOME") {
        dirs.push(PathBuf::from(x).join("applications"));
    } else if let Some(h) = std::env::var_os("HOME") {
        dirs.push(PathBuf::from(h).join(".local/share/applications"));
    }
    let sys =
        std::env::var_os("XDG_DATA_DIRS").unwrap_or_else(|| "/usr/local/share:/usr/share".into());
    dirs.extend(
        std::env::split_paths(&sys)
            .filter(|p| p.is_absolute())
            .take(16)
            .map(|p| p.join("applications")),
    );
    dirs
}
fn collect(
    root: &Path,
    dir: &Path,
    depth: usize,
    out: &mut Vec<(String, PathBuf)>,
    budget: &mut usize,
    deadline: Instant,
) {
    if depth > 4
        || *budget == 0
        || Instant::now() >= deadline
        || !std::fs::symlink_metadata(dir).is_ok_and(|md| md.is_dir())
    {
        return;
    }
    if let Ok(entries) = std::fs::read_dir(dir) {
        let mut entries = entries
            .take(*budget)
            .inspect(|_| *budget -= 1)
            .flatten()
            .collect::<Vec<_>>();
        entries.sort_by_key(|e| e.file_name());
        for e in entries {
            if Instant::now() >= deadline {
                break;
            }
            let path = e.path();
            if e.file_type().is_ok_and(|f| f.is_dir()) {
                collect(root, &path, depth + 1, out, budget, deadline);
                continue;
            }
            if !e.file_type().is_ok_and(|f| f.is_file()) {
                continue;
            }
            if path.extension().is_none_or(|s| s != "desktop") {
                continue;
            }
            if let Ok(rel) = path.strip_prefix(root) {
                let id = rel.to_string_lossy().replace('/', "-");
                if safe_id(&id) {
                    out.push((id, path));
                }
            }
        }
    }
}
fn file_identity(md: &std::fs::Metadata) -> (u64, u64, i64, i64, u64) {
    (md.dev(), md.ino(), md.mtime(), md.mtime_nsec(), md.len())
}
fn catalog() -> (Vec<App>, bool) {
    let mut seen = HashSet::new();
    let mut apps = Vec::new();
    let mut candidates = Vec::new();
    let mut budget = 8192;
    let deadline = Instant::now() + Duration::from_secs(2);
    for dir in desktop_dirs() {
        collect(&dir, &dir, 0, &mut candidates, &mut budget, deadline);
    }
    for (id, path) in candidates {
        if Instant::now() >= deadline {
            break;
        }
        if !seen.insert(id.clone()) {
            continue;
        }
        let Ok(meta) = std::fs::symlink_metadata(&path) else {
            continue;
        };
        if !meta.is_file() || meta.len() > 65536 {
            continue;
        }
        let Ok(mut file) = std::fs::OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
            .open(&path)
        else {
            continue;
        };
        if !file
            .metadata()
            .is_ok_and(|md| md.is_file() && file_identity(&md) == file_identity(&meta))
        {
            continue;
        }
        use std::io::Read;
        let mut bytes = Vec::new();
        if (&mut file).take(65537).read_to_end(&mut bytes).is_err() || bytes.len() > 65536 {
            continue;
        }
        if !file
            .metadata()
            .is_ok_and(|md| md.is_file() && file_identity(&md) == file_identity(&meta))
        {
            continue;
        }
        let Ok(s) = String::from_utf8(bytes) else {
            continue;
        };
        let fields = desktop_fields(&s);
        if fields.get("Type") != Some(&"Application")
            || fields.get("Hidden") == Some(&"true")
            || fields.get("NoDisplay") == Some(&"true")
        {
            continue;
        }
        // Respect OnlyShowIn/NotShowIn using the session's declared desktops.
        let desktop = std::env::var("XDG_CURRENT_DESKTOP").unwrap_or_default();
        let matches_desktop = |v: &str| {
            v.split(';')
                .any(|x| !x.is_empty() && desktop.split(':').any(|d| d == x))
        };
        if fields
            .get("OnlyShowIn")
            .is_some_and(|v| !matches_desktop(v))
            || fields.get("NotShowIn").is_some_and(|v| matches_desktop(v))
        {
            continue;
        }
        let Some(name) = fields
            .get("Name")
            .filter(|n| !n.is_empty() && n.len() <= 200)
        else {
            continue;
        };
        let categories = fields
            .get("Categories")
            .map(|s| {
                s.split(';')
                    .filter(|x| !x.is_empty() && x.len() <= 80)
                    .take(24)
                    .map(str::to_owned)
                    .collect()
            })
            .unwrap_or_default();
        apps.push(App {
            id,
            path,
            name: (*name).to_owned(),
            categories,
            startup_class: fields
                .get("StartupWMClass")
                .filter(|v| v.len() <= 200)
                .map(|v| (*v).to_owned()),
            identity: file_identity(&meta),
        });
    }
    apps.sort_by(|a, b| a.name.cmp(&b.name).then(a.id.cmp(&b.id)));
    (apps, budget == 0 || Instant::now() >= deadline)
}
fn bounded_list(mut rows: Vec<Value>) -> (Vec<Value>, usize, bool) {
    const CAP: usize = 256 * 1024;
    let total = rows.len();
    let mut used = 2;
    let n = rows
        .iter()
        .take_while(|v| {
            used += v.to_string().len() + 1;
            used <= CAP
        })
        .count();
    rows.truncate(n);
    (rows, total, n != total)
}
fn app_summary(a: &App) -> Value {
    json!({"application_id":a.id,"name":a.name,"categories":a.categories,"startup_class":a.startup_class})
}
fn package_name(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 160
        && s.as_bytes()[0].is_ascii_alphanumeric()
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"@._+-".contains(&b))
}
async fn installed() -> Result<Vec<Value>, ToolError> {
    let bytes = command("pacman", &["-Q"], 1024 * 1024, 5).await?;
    let out = String::from_utf8(bytes)
        .map_err(|_| err("backend_failed", "Package inventory encoding"))?;
    out.lines()
        .map(|line| {
            let (name, version) = line
                .split_once(' ')
                .filter(|(n, v)| package_name(n) && !v.is_empty() && v.len() <= 160)
                .ok_or_else(|| err("backend_failed", "Invalid package inventory row"))?;
            Ok(json!({"name":name,"version":version}))
        })
        .collect::<Result<Vec<_>, ToolError>>()
}
pub(super) async fn call(name: &str, args: &Value) -> Result<ToolOutput, ToolError> {
    match name {
        "list_apps" | "launch_app" => {
            require_unlocked().await?;
            let (apps, incomplete) = tokio::task::spawn_blocking(catalog)
                .await
                .map_err(|_| err("backend_failed", "Catalog worker failed"))?;
            if name == "list_apps" {
                let q = args["query"].as_str().unwrap_or("").to_lowercase();
                if q.len() > 160 {
                    return Err(err("invalid_argument", "Query too long"));
                }
                let list = apps
                    .iter()
                    .filter(|a| {
                        a.id.to_lowercase().contains(&q)
                            || a.name.to_lowercase().contains(&q)
                            || a.categories.iter().any(|c| c.to_lowercase().contains(&q))
                    })
                    .map(app_summary)
                    .collect::<Vec<_>>();
                let (list, total, truncated) = bounded_list(list);
                return Ok(ToolOutput::json(
                    json!({"state":"NO_EFFECT","backend":"desktop-entry-catalog","count":list.len(),"matched_count":total,"truncated":truncated||incomplete,"inventory_complete":!incomplete,"apps":list}),
                ));
            }
            if incomplete {
                return Err(err(
                    "deadline_exceeded",
                    "Catalog incomplete; cannot prove exact installed app identity",
                ));
            }
            let id = required_string(args, "application_id")?;
            if !safe_id(id) {
                return Err(err("invalid_argument", "Invalid desktop entry ID"));
            }
            let app = apps
                .iter()
                .find(|a| a.id == id)
                .ok_or_else(|| err("not_found", "Desktop entry absent or not visible"))?;
            let path = app
                .path
                .to_str()
                .filter(|s| s.starts_with('/'))
                .ok_or_else(|| err("backend_failed", "Invalid catalog path"))?;
            // GIO executes the installed entry as intended, no shell evaluation or arbitrary args from client.
            require_unlocked().await?;
            if !std::fs::symlink_metadata(&app.path)
                .is_ok_and(|md| md.is_file() && file_identity(&md) == app.identity)
            {
                return Err(err("stale", "Desktop entry identity changed before launch"));
            }
            check_cancel()?;
            command("gio", &["launch", path], 8192, 4)
                .await
                .map_err(|_| {
                    err(
                        "uncertain_effect",
                        "App launch failed or timed out; inspect before retry",
                    )
                })?;
            Ok(ToolOutput::json(
                json!({"state":"APPLIED_UNVERIFIED","backend":"gio-launch","application":app_summary(app),"verification":"Launch accepted; new window not proven"}),
            ))
        }
        "list_packages" => {
            let q = args["query"].as_str().unwrap_or("").to_lowercase();
            if q.len() > 160 {
                return Err(err("invalid_argument", "Query too long"));
            }
            let list = installed()
                .await?
                .into_iter()
                .filter(|v| {
                    v["name"]
                        .as_str()
                        .is_some_and(|s| s.to_lowercase().contains(&q))
                })
                .collect::<Vec<_>>();
            let (list, total, truncated) = bounded_list(list);
            Ok(ToolOutput::json(
                json!({"state":"NO_EFFECT","backend":"pacman -Q","count":list.len(),"matched_count":total,"truncated":truncated,"packages":list}),
            ))
        }
        "package_info" => {
            let name = required_string(args, "name")?;
            if !package_name(name) {
                return Err(err("invalid_argument", "Invalid exact package name"));
            }
            if !installed().await?.iter().any(|p| p["name"] == name) {
                return Ok(ToolOutput::json(
                    json!({"state":"NO_EFFECT","backend":"pacman -Q","name":name,"installed":false}),
                ));
            }
            let text = command("pacman", &["-Qi", "--", name], 65536, 5).await?;
            Ok(ToolOutput::json(
                json!({"state":"NO_EFFECT","backend":"pacman -Qi","name":name,"installed":true,"info":String::from_utf8_lossy(&text)}),
            ))
        }
        _ => Err(err("unsupported", "Unknown catalog operation")),
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn bounded_output_has_explicit_truncation() {
        let (rows, total, truncated) = bounded_list(vec![json!("x".repeat(200000)); 2]);
        assert_eq!(rows.len(), 1);
        assert_eq!(total, 2);
        assert!(truncated);
    }
    #[test]
    fn exact_ids() {
        assert!(safe_id("org.example.App.desktop"));
        assert!(!safe_id("../x.desktop"));
        assert!(!safe_id("--x.desktop"));
        assert!(!package_name("-Syu"));
        assert!(package_name("hyprland"));
    }
    #[test]
    fn desktop_section() {
        let d = desktop_fields(
            "[Desktop Entry]\nName=Hello\nType=Application\n[Desktop Action Other]\nName=Wrong\n",
        );
        assert_eq!(d["Name"], "Hello");
    }
}
