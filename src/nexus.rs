//! Nexus Mods access: the public GraphQL API for listing, the v1 REST API (personal API key) for downloads.
use serde::Deserialize;
use serde_json::{json, Value};
use std::io::Read;
use std::sync::Arc;
use crate::ui::t;

pub const GAME_DOMAIN: &str = "deeprockgalacticroguecore";
pub const GAME_ID: u32 = 9293;
const GQL: &str = "https://api.nexusmods.com/v2/graphql";
const V1: &str = "https://api.nexusmods.com/v1";

#[derive(Clone, Debug, Default)]
pub struct NexusMod {
    pub id: u32,
    pub name: String,
    pub summary: String,
    pub author: String,
    pub version: String,
    pub category: String,
    pub endorsements: u64,
    pub downloads: u64,
    pub updated: String,
    pub created: String,
    pub adult: bool,
    pub thumb: String,
    pub picture: String,
}

#[derive(Clone, Debug)]
pub struct NexusFile {
    pub id: u32,
    pub name: String,
    pub version: String,
    pub category: String,
    pub size: u64,
    pub description: String,
    /// Upload time (Unix seconds).
    pub date: u64,
    /// Nexus "file group": newer versions of the same file share it.
    pub group: u64,
    /// The file's download name on Nexus, e.g. "DeepRockTimer45-4-1-1780011301.zip".
    pub uri: String,
}

#[derive(Clone, Debug, Deserialize)]
pub struct NexusUser {
    pub name: String,
    pub is_premium: bool,
}

pub fn agent() -> ureq::Agent {
    let tls = native_tls::TlsConnector::new().expect("TLS");
    ureq::AgentBuilder::new()
        .tls_connector(Arc::new(tls))
        .user_agent("CoreModManager/0.1")
        .build()
}

fn gql(query: &str) -> Result<Value, String> {
    let v: Value = agent()
        .post(GQL)
        .send_json(json!({ "query": query }))
        .map_err(|e| e.to_string())?
        .into_json()
        .map_err(|e| e.to_string())?;
    if let Some(err) = v.get("errors") {
        return Err(err.to_string());
    }
    Ok(v["data"].clone())
}

fn s(v: &Value) -> String {
    v.as_str().unwrap_or_default().to_string()
}

/// Every mod of the game (137 at the time of writing), fetched in pages of 100.
pub fn fetch_all_mods() -> Result<Vec<NexusMod>, String> {
    let mut out = Vec::new();
    loop {
        let q = format!(
            r#"query {{ mods(filter: {{ gameDomainName: [{{ value: "{GAME_DOMAIN}" }}] }}, sort: [{{ endorsements: {{ direction: DESC }} }}], count: 100, offset: {}) {{ totalCount nodes {{ modId name summary author uploader {{ name }} endorsements downloads version updatedAt createdAt adultContent pictureUrl thumbnailUrl modCategory {{ name }} }} }} }}"#,
            out.len()
        );
        let d = gql(&q)?;
        let total = d["mods"]["totalCount"].as_u64().unwrap_or(0) as usize;
        let nodes = d["mods"]["nodes"].as_array().cloned().unwrap_or_default();
        if nodes.is_empty() {
            break;
        }
        for n in nodes {
            let author = if s(&n["author"]).trim().is_empty() { s(&n["uploader"]["name"]) } else { s(&n["author"]).trim().to_string() };
            out.push(NexusMod {
                id: n["modId"].as_u64().unwrap_or(0) as u32,
                name: s(&n["name"]),
                summary: html_unescape(&s(&n["summary"])),
                author,
                version: s(&n["version"]),
                category: s(&n["modCategory"]["name"]),
                endorsements: n["endorsements"].as_u64().unwrap_or(0),
                downloads: n["downloads"].as_u64().unwrap_or(0),
                updated: s(&n["updatedAt"]),
                created: s(&n["createdAt"]),
                adult: n["adultContent"].as_bool().unwrap_or(false),
                thumb: s(&n["thumbnailUrl"]),
                picture: s(&n["pictureUrl"]),
            });
        }
        if out.len() >= total {
            break;
        }
    }
    Ok(out)
}

/// Long description (BBCode stripped) and the downloadable files of one mod.
const FILE_FIELDS: &str = "fileId name version category sizeInBytes description date groupId uri";

fn parse_file(f: &Value) -> NexusFile {
    NexusFile {
        id: f["fileId"].as_u64().unwrap_or(0) as u32,
        name: s(&f["name"]),
        version: s(&f["version"]),
        category: s(&f["category"]),
        size: s(&f["sizeInBytes"]).parse().unwrap_or(0),
        description: strip_bbcode(&s(&f["description"])),
        date: f["date"].as_u64().unwrap_or(0),
        group: f["groupId"].as_u64().unwrap_or(0),
        uri: s(&f["uri"]),
    }
}

/// The files of several mods in one request (for checking installed mods for updates).
pub fn fetch_files(mod_ids: &[u32]) -> Result<std::collections::HashMap<u32, Vec<NexusFile>>, String> {
    let mut out = std::collections::HashMap::new();
    // shortcut: 50 aliases per request keeps the query small; more mods just take more requests.
    for chunk in mod_ids.chunks(50) {
        let parts: String = chunk.iter().map(|id| format!("m{id}: modFiles(modId: {id}, gameId: {GAME_ID}) {{ {FILE_FIELDS} }} ")).collect();
        let d = gql(&format!("query {{ {parts}}}"))?;
        for id in chunk {
            let files = d[format!("m{id}")].as_array().map(|a| a.iter().map(parse_file).collect()).unwrap_or_default();
            out.insert(*id, files);
        }
    }
    Ok(out)
}

/// Nexus's manual-download names: "<file name> <mod id> <version> <YYYY-MM-DDTHH-MMZ> <code>.zip"
/// (e.g. "EventsProgressHUD V2 EN and CN 121 2 2026-11-21T07-15Z S2Mnoz5wy.zip") -> (file name, mod id).
pub fn parse_download_name(file_name: &str) -> Option<(String, u32)> {
    let stem = file_name.rsplit_once('.').map_or(file_name, |(s, _)| s);
    let stem = match stem.rfind(" (") {
        Some(i) if stem.ends_with(')') => &stem[..i],
        _ => stem,
    };
    let tokens: Vec<&str> = stem.split(' ').filter(|t| !t.is_empty()).collect();
    let n = tokens.len();
    if n < 5 {
        return None;
    }
    let date = tokens[n - 2];
    let dated = date.len() >= 16 && date.as_bytes()[..4].iter().all(u8::is_ascii_digit) && date.contains('T') && date.ends_with('Z');
    if !dated {
        return None;
    }
    Some((tokens[..n - 4].join(" "), tokens[n - 4].parse().ok()?))
}

fn letters(s: &str) -> String {
    s.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect()
}

/// Whether a file that appeared in the Downloads folder is Nexus file `uri` (named `title`) of mod `mod_id`.
/// Browsers add " (1)" to repeated downloads; unfinished downloads are never a match.
pub fn is_nexus_download(file_name: &str, uri: &str, title: &str, mod_id: u32) -> bool {
    let lower = file_name.to_lowercase();
    if [".crdownload", ".part", ".tmp", ".download", ".partial"].iter().any(|x| lower.ends_with(x)) {
        return false;
    }
    if let Some((name, id)) = parse_download_name(file_name) {
        return id == mod_id && (title.is_empty() || letters(&name) == letters(title));
    }
    let base = |n: &str| -> String {
        let n = n.to_lowercase();
        let (stem, ext) = n.rsplit_once('.').unwrap_or((n.as_str(), ""));
        let stem = match stem.rfind(" (") {
            Some(i) if stem.ends_with(')') => &stem[..i],
            _ => stem,
        };
        format!("{stem}.{ext}")
    };
    if !uri.is_empty() {
        return base(file_name) == base(uri);
    }
    lower.contains(&format!("-{mod_id}-"))
}

/// A file that is still offered (not archived, old or deleted).
pub fn is_live(f: &NexusFile) -> bool {
    !matches!(f.category.as_str(), "ARCHIVED" | "OLD_VERSION" | "DELETED" | "REMOVED")
}

/// The newest file that updates what's installed: a newer live file in the installed file's
/// group when the installed file is known; otherwise, for a .pak found in the game folder,
/// the newest main file when its version differs from the version in the .pak's name.
pub fn pending_update<'a>(files: &'a [NexusFile], installed_file: Option<u32>, pak_names: &[String]) -> Option<&'a NexusFile> {
    let newest = |it: Box<dyn Iterator<Item = &'a NexusFile> + 'a>| it.max_by_key(|f| f.date);
    match installed_file.and_then(|id| files.iter().find(|f| f.id == id)) {
        Some(cur) => newest(Box::new(files.iter().filter(move |f| is_live(f) && f.id != cur.id && f.date > cur.date && (cur.group == 0 || f.group == cur.group)))),
        None if installed_file.is_some() => newest(Box::new(files.iter().filter(|f| is_live(f) && f.category == "MAIN"))),
        None => {
            let local = pak_names.iter().find_map(|n| version_in_name(n))?;
            let latest = newest(Box::new(files.iter().filter(|f| is_live(f) && matches!(f.category.as_str(), "MAIN" | "UPDATE"))))?;
            (norm_version(&latest.version) != norm_version(&local)).then_some(latest)
        }
    }
}

/// "WorkbenchFullControlV2.3_P.pak" -> "2.3", "HeatCrosshair-1.0.0_P.pak" -> "1.0.0", "Bhop_P.pak" -> None.
pub fn version_in_name(name: &str) -> Option<String> {
    let stem = name.rsplit_once('.').map_or(name, |(s, _)| s);
    let stem = stem.strip_suffix("_P").or_else(|| stem.strip_suffix("_p")).unwrap_or(stem);
    let b = stem.as_bytes();
    let mut best = None;
    for i in 0..b.len() {
        let starts = b[i].is_ascii_digit() && (i == 0 || !b[i - 1].is_ascii_digit() && b[i - 1] != b'.');
        // A version is "v1"/"V2.3" or a dotted number like "1.0.0", after a separator or the letter v.
        if !starts {
            continue;
        }
        let after_v = i > 0 && (b[i - 1] == b'v' || b[i - 1] == b'V');
        let end = (i..b.len()).find(|&j| !(b[j].is_ascii_digit() || b[j] == b'.')).unwrap_or(b.len());
        let v = stem[i..end].trim_end_matches('.');
        if after_v || v.contains('.') {
            best = Some(v.to_string());
        }
    }
    best
}

/// "v2.30" and "2.3.0" compare equal to "2.3".
/// "v2.0" and "2.0.0" are the same version.
pub fn same_version(a: &str, b: &str) -> bool {
    norm_version(a) == norm_version(b)
}

fn norm_version(v: &str) -> String {
    let parts: Vec<String> = v.trim().trim_start_matches(['v', 'V']).split('.').map(|p| p.trim_start_matches('0').to_string()).collect();
    let mut parts: Vec<String> = parts.into_iter().map(|p| if p.is_empty() { "0".into() } else { p }).collect();
    while parts.len() > 1 && parts.last().map_or(false, |p| p == "0") {
        parts.pop();
    }
    parts.join(".")
}

pub fn fetch_detail(mod_id: u32) -> Result<(String, Vec<NexusFile>), String> {
    let q = format!(
        r#"query {{ m: mod(modId: {mod_id}, gameId: {GAME_ID}) {{ description }} f: modFiles(modId: {mod_id}, gameId: {GAME_ID}) {{ {FILE_FIELDS} }} }}"#
    );
    let d = gql(&q)?;
    let desc = strip_bbcode(&s(&d["m"]["description"]));
    let mut files: Vec<NexusFile> = d["f"]
        .as_array()
        .cloned()
        .unwrap_or_default()
        .iter()
        .map(parse_file)
        .collect();
    // MAIN first, then OPTIONAL, UPDATE, MISCELLANEOUS; ARCHIVED last; newest id first inside a group.
    let rank = |c: &str| match c { "MAIN" => 0, "OPTIONAL" => 1, "UPDATE" => 2, "ARCHIVED" | "OLD_VERSION" => 9, _ => 3 };
    files.sort_by(|a, b| rank(&a.category).cmp(&rank(&b.category)).then(b.id.cmp(&a.id)));
    Ok((desc, files))
}

pub fn validate_key(key: &str) -> Result<NexusUser, String> {
    agent()
        .get(&format!("{V1}/users/validate.json"))
        .set("apikey", key)
        .call()
        .map_err(|e| match e {
            ureq::Error::Status(401, _) => t("API-Schlüssel ungültig", "Invalid API key").to_string(),
            e => e.to_string(),
        })?
        .into_json()
        .map_err(|e| e.to_string())
}

/// Download URL for a file. Premium accounts need only the key; free accounts need the
/// key/expires pair from a "Mod Manager Download" (nxm://) link.
pub fn download_url(key: &str, mod_id: u32, file_id: u32, nxm: Option<(&str, &str)>) -> Result<String, String> {
    let mut url = format!("{V1}/games/{GAME_DOMAIN}/mods/{mod_id}/files/{file_id}/download_link.json");
    if let Some((k, e)) = nxm {
        url.push_str(&format!("?key={k}&expires={e}"));
    }
    let v: Value = agent()
        .get(&url)
        .set("apikey", key)
        .call()
        .map_err(|e| match e {
            ureq::Error::Status(403, _) => t("Direkter Download nur mit Nexus Premium. Nutze \"Mod Manager Download\" auf Nexus.", "Direct downloads need Nexus Premium. Use \"Mod Manager Download\" on Nexus.").to_string(),
            ureq::Error::Status(401, _) => t("API-Schlüssel ungültig", "Invalid API key").to_string(),
            e => e.to_string(),
        })?
        .into_json()
        .map_err(|e| e.to_string())?;
    v.get(0).and_then(|x| x["URI"].as_str()).map(String::from).ok_or_else(|| t("Kein Download-Link erhalten", "No download link received").into())
}

/// Streams a URL to `dest`, reporting (done, total) bytes.
pub fn download_to(url: &str, dest: &std::path::Path, mut progress: impl FnMut(u64, u64)) -> Result<(), String> {
    let resp = agent().get(url).call().map_err(|e| e.to_string())?;
    let total: u64 = resp.header("Content-Length").and_then(|v| v.parse().ok()).unwrap_or(0);
    let mut reader = resp.into_reader();
    let tmp = dest.with_extension("part");
    let mut f = std::fs::File::create(&tmp).map_err(|e| e.to_string())?;
    let mut buf = vec![0u8; 64 * 1024];
    let mut done = 0u64;
    loop {
        let n = reader.read(&mut buf).map_err(|e| e.to_string())?;
        if n == 0 {
            break;
        }
        std::io::Write::write_all(&mut f, &buf[..n]).map_err(|e| e.to_string())?;
        done += n as u64;
        progress(done, total);
    }
    drop(f);
    std::fs::rename(&tmp, dest).map_err(|e| e.to_string())
}

/// The game's latest public patch.
#[derive(Clone, Debug, Default)]
pub struct GamePatch {
    /// Steam build id of the public branch ("" when unknown).
    pub buildid: String,
    /// When that build went public (Unix seconds).
    pub released: u64,
    /// Version from the patch notes title, e.g. "EA 03.04.00" ("" when unknown).
    pub name: String,
}

/// Public build from steamcmd.net and the version name from Steam's own patch-notes feed;
/// either may fail, the other still counts.
pub fn fetch_game_patch() -> Result<GamePatch, String> {
    let mut p = GamePatch::default();
    let build = agent().get("https://api.steamcmd.net/v1/info/2605790").call().map_err(|e| e.to_string()).and_then(|r| r.into_json::<Value>().map_err(|e| e.to_string()));
    if let Ok(v) = &build {
        let b = &v["data"]["2605790"]["depots"]["branches"]["public"];
        p.buildid = s(&b["buildid"]);
        p.released = s(&b["timeupdated"]).parse().unwrap_or(0);
    }
    let news = agent()
        .get("https://api.steampowered.com/ISteamNews/GetNewsForApp/v2/?appid=2605790&count=20&maxlength=1&feeds=steam_community_announcements")
        .call()
        .map_err(|e| e.to_string())
        .and_then(|r| r.into_json::<Value>().map_err(|e| e.to_string()));
    if let Ok(v) = &news {
        let items = v["appnews"]["newsitems"].as_array().cloned().unwrap_or_default();
        if let Some((name, date)) = items.iter().find_map(|n| patch_name(&s(&n["title"])).map(|name| (name, n["date"].as_u64().unwrap_or(0)))) {
            p.name = name;
            if p.released == 0 {
                p.released = date;
            }
        }
    }
    match (build, news) {
        (Err(a), Err(b)) => Err(format!("{a}; {b}")),
        _ => Ok(p),
    }
}

/// "PATCH NOTES - RC: EA:03:04:00" -> "EA 03.04.00"; None for posts that aren't patches.
fn patch_name(title: &str) -> Option<String> {
    let up = title.to_uppercase();
    if !(up.contains("PATCH NOTES") || up.contains("HOT FIX") || up.contains("HOTFIX")) {
        return None;
    }
    let i = up.find("EA")?;
    let ver: String = up[i + 2..].trim_start_matches([':', ' ']).chars().take_while(|c| c.is_ascii_digit() || *c == ':' || *c == '.').collect();
    (!ver.is_empty()).then(|| format!("EA {}", ver.replace(':', ".")))
}

pub const WIKI_MAIN: &str = "https://deeprockgalactic.wiki.gg/wiki/Rogue_Core:Main";

/// The wiki's Rogue Core pages (namespace 6000) sorted into sections; titles without "Rogue Core:".
#[derive(Clone, Debug, Default)]
pub struct WikiIndex {
    pub classes: Vec<String>,
    pub basics: Vec<String>,
    pub equipment: Vec<String>,
    pub creatures: Vec<String>,
    pub other: Vec<String>,
    /// Picture address per page title, for weapons, equipment and enemies that have one.
    pub icons: std::collections::HashMap<String, String>,
    /// Equipment by the wiki's own groups (Weapons, Support Tools, Grenades…).
    pub gear: Vec<(String, Vec<String>)>,
}

/// Image file titles ("File:…") shown on a wiki page.
fn wiki_images(page: &str) -> Result<Vec<String>, String> {
    let v = wiki_get(&[("action", "query"), ("prop", "images"), ("imlimit", "500"), ("titles", page)])?;
    Ok(v["query"]["pages"].as_object().into_iter().flat_map(|m| m.values()).flat_map(|p| p["images"].as_array().cloned().unwrap_or_default()).map(|i| s(&i["title"])).collect())
}

/// Letters and digits of a file or page name, without the words the wiki adds to file names.
fn icon_key(name: &str) -> String {
    let mut n = name.to_lowercase();
    n = n.trim_start_matches("file:").rsplit_once('.').map_or(n.clone(), |(a, _)| a.to_string());
    for noise in ["icon ", " simple", " simplified", " simpple", "rogue core ", "rogure core ", "rc ", " render", "(transparent)", " transparent", "throwable ", "-bg remover", " bg removed"] {
        n = n.replace(noise, " ");
    }
    n.chars().filter(|c| c.is_alphanumeric()).collect()
}

/// The best picture for a page: same name first, else a name that contains the other (4+ letters).
/// `files` come in order of preference.
pub fn pick_icon<'a>(page: &str, files: &'a [String]) -> Option<&'a String> {
    let k = icon_key(page);
    let keys: Vec<String> = files.iter().map(|f| icon_key(f)).collect();
    if let Some(i) = keys.iter().position(|f| *f == k) {
        return Some(&files[i]);
    }
    keys.iter().position(|f| f.len().min(k.len()) >= 4 && (f.contains(&k) || k.contains(f.as_str()))).map(|i| &files[i])
}

const WIKI_API: &str = "https://deeprockgalactic.wiki.gg/api.php";
const WIKI_NS: &str = "Rogue Core:";
pub const WIKI_CLASSES: [&str; 5] = ["Falconer", "Guardian", "Retcon", "Slicer", "Spotter"];

fn wiki_get(params: &[(&str, &str)]) -> Result<Value, String> {
    let mut req = agent().get(WIKI_API).query("format", "json");
    for (k, v) in params {
        req = req.query(k, v);
    }
    req.call().map_err(|e| e.to_string())?.into_json().map_err(|e| e.to_string())
}

/// Pages in the Rogue Core namespace that a page links to.
fn wiki_links(page: &str) -> Result<Vec<String>, String> {
    let v = wiki_get(&[("action", "parse"), ("page", page), ("prop", "links")])?;
    Ok(v["parse"]["links"].as_array().into_iter().flatten().filter(|l| l["ns"] == 6000 && l.get("exists").is_some()).map(|l| s(&l["*"])).collect())
}

/// Loads every real page once (no redirects) and groups them by the wiki's own overview pages.
pub fn wiki_index() -> Result<WikiIndex, String> {
    let mut all = Vec::new();
    let mut cont = String::new();
    loop {
        let mut p = vec![("action", "query"), ("list", "allpages"), ("apnamespace", "6000"), ("apfilterredir", "nonredirects"), ("aplimit", "500")];
        if !cont.is_empty() {
            p.push(("apcontinue", cont.as_str()));
        }
        let v = wiki_get(&p)?;
        all.extend(v["query"]["allpages"].as_array().into_iter().flatten().map(|x| s(&x["title"])));
        match v["continue"]["apcontinue"].as_str() {
            Some(c) if all.len() < 5000 => cont = c.to_string(),
            _ => break,
        }
    }
    let (main, equip, creatures) = (wiki_links("Rogue_Core:Main")?, wiki_links("Rogue_Core:Equipment")?, wiki_links("Rogue_Core:Creatures")?);
    let mut idx = group_wiki(&all, &main, &equip, &creatures);
    // Pictures and groups are a nice-to-have: without them the page still works.
    let gear_art = wiki_gear_art().unwrap_or_default();
    for (heading, pairs) in wiki_gear_sections().unwrap_or_default() {
        let mut pages = Vec::new();
        for (page, img) in pairs {
            let page = page.strip_prefix(WIKI_NS).unwrap_or(&page).to_string();
            if !idx.equipment.contains(&page) || idx.gear.iter().any(|(_, g)| g.contains(&page)) {
                continue;
            }
            if let Some(f) = img.as_deref().map(|i| pick_gear_art(&page, i, &gear_art)) {
                idx.icons.insert(page.clone(), file_url(&f));
            }
            pages.push(page);
        }
        if !pages.is_empty() {
            idx.gear.push((heading, pages));
        }
    }
    let mut files: Vec<String> = [wiki_images("Rogue_Core:Equipment"), wiki_images("Rogue_Core:Creatures")].into_iter().flatten().flatten().filter(|f| f.ends_with(".png")).collect();
    // Big renders first, then the small "Icon … Simple" pictures as the fallback.
    files.sort_by_key(|f| f.starts_with("File:Icon ") && f.contains(" Simple"));
    for page in idx.equipment.iter().chain(&idx.creatures) {
        if idx.icons.contains_key(page) {
            continue;
        }
        if let Some(f) = pick_icon(page, &files) {
            idx.icons.insert(page.clone(), file_url(f));
        }
    }
    Ok(idx)
}

/// The game's own gear pictures on the wiki ("GearGraphic_…", one style for all).
fn wiki_gear_art() -> Result<Vec<String>, String> {
    let v = wiki_get(&[("action", "query"), ("list", "allimages"), ("aiprefix", "GearGraphic"), ("ailimit", "500")])?;
    Ok(v["query"]["allimages"].as_array().into_iter().flatten().map(|i| s(&i["name"])).collect())
}

/// The equipment page's smallest sections (Weapons, Support Tools, Grenades…): each with its
/// pages and, in the same order, the picture shown next to each.
fn wiki_gear_sections() -> Result<Vec<(String, Vec<(String, Option<String>)>)>, String> {
    let v = wiki_get(&[("action", "parse"), ("page", "Rogue_Core:Equipment"), ("prop", "sections")])?;
    let secs = v["parse"]["sections"].as_array().cloned().unwrap_or_default();
    let level = |i: usize| secs.get(i).and_then(|x| s(&x["level"]).parse::<u32>().ok()).unwrap_or(0);
    let mut out = Vec::new();
    for (i, sec) in secs.iter().enumerate() {
        // Sections with subsections would repeat their children's pages.
        if level(i + 1) > level(i) || s(&sec["line"]) == "Reclaimer Tech" {
            continue;
        }
        let n = s(&sec["index"]);
        let p = wiki_get(&[("action", "parse"), ("page", "Rogue_Core:Equipment"), ("section", &n), ("prop", "links|images")])?;
        let links: Vec<String> = p["parse"]["links"].as_array().into_iter().flatten().filter(|l| l["ns"] == 6000 && l.get("exists").is_some()).map(|l| s(&l["*"])).collect();
        let images: Vec<String> = p["parse"]["images"].as_array().into_iter().flatten().map(s).collect();
        let pairs = links.into_iter().enumerate().map(|(k, l)| (l, images.get(k).cloned())).collect();
        out.push((s(&sec["line"]), pairs));
    }
    Ok(out)
}

/// The picture shown for a page, swapped for the matching GearGraphic one when it's another style.
fn pick_gear_art(page: &str, img: &str, art: &[String]) -> String {
    if img.starts_with("GearGraphic") {
        return img.to_string();
    }
    let key = |n: &str| icon_key(&n.replace("GearGraphic_", "").replace('_', " "));
    let (ik, pk) = (key(img), key(page));
    art.iter().find(|a| {
        let ak = key(a);
        ak.len() >= 4 && ((ak.starts_with(&ik) && ik.len() >= 4) || pk.starts_with(&ak))
    })
    .cloned()
    .unwrap_or_else(|| img.to_string())
}

/// A wiki page in short: picture, key facts (infobox and stats), quote and text.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct WikiArticle {
    pub image: Option<String>,
    pub facts: Vec<(String, String)>,
    pub quote: Option<String>,
    pub blocks: Vec<WikiBlock>,
    /// Picture address per `⟦icon⟧` name used in the text.
    pub icons: std::collections::HashMap<String, String>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum WikiBlock {
    Heading(String),
    Text(String),
    Bullet(String),
    /// Rows of cells (the first row is usually the header).
    Table(Vec<Vec<String>>),
    /// Pictures with their captions.
    Images(Vec<(String, String)>),
}

pub fn wiki_article(title: &str) -> Result<WikiArticle, String> {
    let page = format!("{WIKI_NS}{title}");
    let v = wiki_get(&[("action", "parse"), ("page", &page), ("prop", "wikitext"), ("redirects", "1")])?;
    let text = v["parse"]["wikitext"]["*"].as_str().ok_or_else(|| s(&v["error"]["info"]))?;
    let mut a = parse_wikitext(title, text);
    let mut names: Vec<String> = Vec::new();
    for b in &a.blocks {
        let texts: Vec<&String> = match b {
            WikiBlock::Heading(t) | WikiBlock::Text(t) | WikiBlock::Bullet(t) => vec![t],
            WikiBlock::Table(rows) => rows.iter().flatten().collect(),
            WikiBlock::Images(_) => vec![],
        };
        for n in texts.into_iter().flat_map(|t| icon_names(t)) {
            if !names.iter().any(|x| x == n) {
                names.push(n.to_string());
            }
        }
    }
    // Icons are a nice-to-have: the page still shows without them.
    if !names.is_empty() {
        a.icons = wiki_icons(&names).unwrap_or_default();
    }
    Ok(a)
}

pub fn file_url(file: &str) -> String {
    let name = file.trim().trim_start_matches("File:").trim_start_matches("file:").replace(' ', "_");
    format!("https://deeprockgalactic.wiki.gg/wiki/Special:FilePath/{}", name.replace('"', "%22"))
}

/// Splits `s` at `sep` where it isn't inside [[ ]] or {{ }}.
fn split_top(s: &str, sep: char) -> Vec<String> {
    let (mut out, mut cur, mut depth) = (Vec::new(), String::new(), 0i32);
    let b: Vec<char> = s.chars().collect();
    let mut i = 0;
    while i < b.len() {
        let two: String = b[i..(i + 2).min(b.len())].iter().collect();
        if two == "[[" || two == "{{" {
            depth += 1;
            cur.push_str(&two);
            i += 2;
            continue;
        }
        if (two == "]]" || two == "}}") && depth > 0 {
            depth -= 1;
            cur.push_str(&two);
            i += 2;
            continue;
        }
        if b[i] == sep && depth == 0 {
            out.push(std::mem::take(&mut cur));
        } else {
            cur.push(b[i]);
        }
        i += 1;
    }
    out.push(cur);
    out
}

/// Wiki markup to plain text: links to their text, bold/italic marks, tags and templates removed.
fn plain(s: &str) -> String {
    let mut out = String::new();
    let mut rest = s;
    while !rest.is_empty() {
        if let Some(r) = rest.strip_prefix("{{") {
            // Inline templates (icons, notes) carry no text worth showing.
            let mut depth = 1;
            let mut end = r.len();
            let mut it = r.char_indices().peekable();
            while let Some((i, c)) = it.next() {
                let next = it.peek().map(|x| x.1);
                if c == '{' && next == Some('{') {
                    depth += 1;
                    it.next();
                } else if c == '}' && next == Some('}') {
                    depth -= 1;
                    it.next();
                    if depth == 0 {
                        end = i + 2;
                        break;
                    }
                }
            }
            rest = &r[end.min(r.len())..];
        } else if let Some(r) = rest.strip_prefix("[[") {
            let end = r.find("]]").unwrap_or(r.len());
            let inner = &r[..end];
            if !inner.to_lowercase().starts_with("file:") && !inner.to_lowercase().starts_with("category:") {
                let text = inner.rsplit('|').next().unwrap_or(inner);
                out.push_str(text.trim_start_matches("Rogue Core:").trim_start_matches("Rogue_Core:").split('#').next().unwrap_or(text));
            }
            rest = &r[(end + 2).min(r.len())..];
        } else if let Some(r) = rest.strip_prefix('<') {
            let end = r.find('>').map_or(r.len(), |e| e + 1);
            let tag = r[..end].to_lowercase();
            if tag.starts_with("br") {
                out.push(' ');
            } else if tag.starts_with("ref") && !tag.ends_with("/>") {
                // Footnotes: skip to their end.
                let close = r.find("</ref>").map_or(r.len(), |e| e + 6);
                rest = &r[close..];
                continue;
            }
            rest = &r[end..];
        } else {
            let c = rest.chars().next().unwrap();
            out.push(c);
            rest = &rest[c.len_utf8()..];
        }
    }
    let out = out.replace("'''", "").replace("''", "");
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Reads the page's templates (infobox, stats, quote, upgrade table) and its text sections.
pub fn parse_wikitext(title: &str, text: &str) -> WikiArticle {
    let text = text.replace("{{PAGENAME}}", title);
    // Gallery lines ("File:x.png|caption") become ordinary picture links.
    let text = match (text.find("<gallery"), text.find("</gallery>")) {
        (Some(a), Some(b)) if b > a => {
            let inner = &text[a..b];
            let pics: String = inner[inner.find('>').map_or(0, |x| x + 1)..].lines().map(str::trim).filter(|l| !l.is_empty()).map(|l| format!("[[{l}]] ")).collect();
            format!("{}\n{pics}\n{}", &text[..a], &text[b + 10..])
        }
        _ => text,
    };
    let mut a = WikiArticle::default();
    let mut body = String::new();
    let mut rest = text.as_str();
    // Top-level templates are taken out of the text and read for their values.
    while let Some(i) = rest.find("{{") {
        body.push_str(&rest[..i]);
        let mut depth = 0;
        let (mut end, mut inner_end) = (rest.len(), rest.len());
        let bytes = rest.as_bytes();
        let mut j = i;
        while j + 1 < bytes.len() {
            if &bytes[j..j + 2] == b"{{" {
                depth += 1;
                j += 2;
            } else if &bytes[j..j + 2] == b"}}" {
                depth -= 1;
                j += 2;
                if depth == 0 {
                    (end, inner_end) = (j, j - 2);
                    break;
                }
            } else {
                j += 1;
            }
        }
        let inner = &rest[i + 2..inner_end.max(i + 2)];
        rest = &rest[end..];
        let parts = split_top(inner, '|');
        let name = parts[0].trim().to_lowercase();
        let mut named = Vec::new();
        let mut positional = Vec::new();
        for p in &parts[1..] {
            match p.split_once('=') {
                Some((k, v)) if !k.contains("[[") && !k.contains("{{") => named.push((k.trim().to_string(), v.trim().to_string())),
                _ => positional.push(p.trim().to_string()),
            }
        }
        let get = |k: &str| named.iter().find(|(n, _)| n.eq_ignore_ascii_case(k)).map(|(_, v)| v.clone());
        // Only the first infobox: later ones describe related things (a spawner, a variant).
        if name.contains("infobox") && a.image.is_none() && a.facts.is_empty() {
            if let Some(img) = get("image").filter(|v| !v.is_empty()) {
                let file = img.trim_start_matches("[[").trim_end_matches("]]").split('|').next().unwrap_or("").to_string();
                a.image.get_or_insert(file_url(&file));
            }
            for (k, v) in &named {
                let (kl, v) = (k.to_lowercase(), plain(v));
                if !["name", "image", "icon", "pitch", "caption"].contains(&kl.as_str()) && !v.is_empty() {
                    a.facts.push((k.clone(), v));
                }
            }
        } else if name == "equipment stats" {
            for (k, v) in &named {
                let kl = k.to_lowercase();
                if kl.ends_with(" name") || kl == "bonus type" || v.is_empty() {
                    continue;
                }
                let label = get(&format!("{k} name")).or_else(|| (kl == "bonus").then(|| get("bonus type")).flatten()).unwrap_or_else(|| {
                    let mut c = k.chars();
                    c.next().map(|f| f.to_uppercase().chain(c).collect()).unwrap_or_default()
                });
                a.facts.push((plain(&label), plain(v)));
            }
        } else if name == "quote" {
            let q = plain(positional.first().map_or("", |s| s.as_str())).trim_matches(['"', '“', '”']).to_string();
            if !q.is_empty() {
                if a.quote.is_none() {
                    a.quote = Some(q);
                } else {
                    body.push_str(&format!("\n\n{q}\n\n"));
                }
            }
        } else if name == "roguecore icon" {
            // Kept as a marker; wiki_article looks up its picture.
            if let Some(n) = positional.first().filter(|n| !n.is_empty()) {
                body.push_str(&format!("⟦{n}⟧"));
            }
        } else if name.contains("upgrade table") {
            for p in positional.iter().map(|p| plain(p)).filter(|p| !p.is_empty()) {
                body.push_str(&format!("\n* {p}"));
            }
            body.push('\n');
        }
    }
    body.push_str(rest);
    let mut para = String::new();
    let flush = |para: &mut String, blocks: &mut Vec<WikiBlock>| {
        let p = plain(para);
        if !p.is_empty() {
            blocks.push(WikiBlock::Text(p));
        }
        para.clear();
    };
    let attr = |s: &str| s.contains('=') && ["style", "width", "colspan", "rowspan", "class", "align"].iter().any(|w| s.contains(w));
    let mut table: Option<Vec<Vec<String>>> = None;
    for line in body.lines() {
        let l = line.trim();
        if l.starts_with("{|") {
            flush(&mut para, &mut a.blocks);
            table = Some(Vec::new());
            continue;
        }
        if let Some(rows) = table.as_mut() {
            let end = l.ends_with("|}");
            let l = l.trim_end_matches("|}").trim();
            if l.starts_with("|-") || rows.is_empty() {
                rows.push(Vec::new());
            }
            if (l.starts_with('|') || l.starts_with('!')) && !l.starts_with("|-") && !l.starts_with("|+") {
                let sep = if l.starts_with('!') { "!!" } else { "||" };
                for cell in l[1..].split(sep) {
                    let parts = split_top(cell, '|');
                    let content = if parts.len() > 1 && attr(&parts[0]) { parts[1..].join("|") } else { cell.to_string() };
                    rows.last_mut().unwrap().push(content);
                }
            } else if !l.starts_with("|-") && !l.starts_with("|+") {
                // A cell going on over several lines.
                if let Some(c) = rows.last_mut().and_then(|r| r.last_mut()) {
                    c.push(' ');
                    c.push_str(l);
                }
            }
            if end {
                let mut rows: Vec<Vec<String>> = table.take().unwrap().iter().map(|r| r.iter().map(|c| plain(c).replace("==", "").trim_matches(['=', ' ']).to_string()).collect::<Vec<_>>()).filter(|r: &Vec<String>| r.iter().any(|c| !c.is_empty())).collect();
                // Columns that are empty everywhere (sound files, unused notes) are left out.
                let cols = rows.iter().map(Vec::len).max().unwrap_or(0);
                for k in (0..cols).rev() {
                    if rows.iter().all(|r| r.get(k).is_none_or(|c| c.is_empty())) {
                        rows.iter_mut().for_each(|r| if k < r.len() { r.remove(k); });
                    }
                }
                if !rows.is_empty() {
                    a.blocks.push(WikiBlock::Table(rows));
                }
            }
            continue;
        }
        let (l, pics) = take_images(l);
        if !pics.is_empty() {
            flush(&mut para, &mut a.blocks);
            match a.blocks.last_mut() {
                Some(WikiBlock::Images(v)) => v.extend(pics),
                _ => a.blocks.push(WikiBlock::Images(pics)),
            }
        }
        let l = l.trim();
        if l.starts_with('=') && l.ends_with('=') && l.len() > 2 {
            flush(&mut para, &mut a.blocks);
            let h = plain(l.trim_matches('='));
            if !h.is_empty() {
                a.blocks.push(WikiBlock::Heading(h));
            }
        } else if let Some(b) = l.strip_prefix('*') {
            flush(&mut para, &mut a.blocks);
            let b = plain(b.trim_start_matches('*'));
            if !b.is_empty() {
                a.blocks.push(WikiBlock::Bullet(b));
            }
        } else if l.is_empty() {
            flush(&mut para, &mut a.blocks);
        } else {
            para.push(' ');
            para.push_str(l);
        }
    }
    flush(&mut para, &mut a.blocks);
    // Headings with nothing under them (an empty gallery, a stub section) are dropped.
    let blocks = std::mem::take(&mut a.blocks);
    for (i, b) in blocks.iter().enumerate() {
        if matches!(b, WikiBlock::Heading(_)) && matches!(blocks.get(i + 1), Some(WikiBlock::Heading(_)) | None) {
            continue;
        }
        a.blocks.push(b.clone());
    }
    a
}

/// Takes the pictures out of a line of wiki text: (the rest, [(picture address, caption)]).
/// Other files (sounds) are dropped.
fn take_images(line: &str) -> (String, Vec<(String, String)>) {
    let (mut rest, mut pics) = (String::new(), Vec::new());
    let mut s = line;
    while let Some(i) = s.find("[[File:").or_else(|| s.find("[[file:")) {
        rest.push_str(&s[..i]);
        let mut depth = 0;
        let mut end = s.len();
        let b = s.as_bytes();
        let mut j = i;
        while j + 1 < b.len() {
            match &b[j..j + 2] {
                b"[[" => (depth += 1, j += 2).1,
                b"]]" => {
                    depth -= 1;
                    j += 2;
                    if depth == 0 {
                        end = j;
                        break;
                    }
                }
                _ => j += 1,
            }
        }
        let inner = s[i + 2..end.saturating_sub(2).max(i + 2)].to_string();
        s = &s[end..];
        let parts = split_top(&inner, '|');
        let file = parts[0][5..].trim().to_string();
        let lower = file.to_lowercase();
        if [".png", ".jpg", ".jpeg", ".gif", ".webp"].iter().any(|e| lower.ends_with(e)) {
            let skip = |p: &str| {
                let p = p.trim().to_lowercase();
                ["thumb", "thumbnail", "left", "right", "center", "none", "frameless", "frame", "border"].contains(&p.as_str()) || p.ends_with("px") || p.starts_with("link=") || p.starts_with("alt=") || p.starts_with("upright")
            };
            let caption = parts[1..].iter().rev().find(|p| !skip(p)).map(|p| plain(p)).unwrap_or_default();
            pics.push((file_url(&file), caption));
        }
    }
    rest.push_str(s);
    (rest, pics)
}

/// The picture behind each `⟦icon⟧` marker, by asking the wiki to draw them all in one go.
fn wiki_icons(names: &[String]) -> Result<std::collections::HashMap<String, String>, String> {
    let text: String = names.iter().enumerate().map(|(i, n)| format!("ICON{i}: {{{{RogueCore Icon|{n}}}}}\n\n")).collect();
    let v: Value = agent()
        .post(WIKI_API)
        .send_form(&[("action", "parse"), ("format", "json"), ("contentmodel", "wikitext"), ("prop", "text"), ("disablelimitreport", "1"), ("text", &text)])
        .map_err(|e| e.to_string())?
        .into_json()
        .map_err(|e| e.to_string())?;
    let html = s(&v["parse"]["text"]["*"]);
    let mut out = std::collections::HashMap::new();
    for (i, n) in names.iter().enumerate() {
        let Some(start) = html.find(&format!("ICON{i}:")) else { continue };
        let part = &html[start..];
        let part = &part[..part[5..].find("ICON").map_or(part.len(), |e| e + 5)];
        if let Some(src) = part.split("src=\"").nth(1).and_then(|x| x.split('"').next()) {
            let src = src.replace("&amp;", "&");
            out.insert(n.clone(), if src.starts_with('/') { format!("https://deeprockgalactic.wiki.gg{src}") } else { src });
        }
    }
    Ok(out)
}

/// Colour (RGB) and wiki icon of an element or effect word ("fire", "Electric", "stunned"…).
pub fn element(word: &str) -> Option<([u8; 3], &'static str)> {
    let w = word.trim_matches(|c: char| !c.is_alphanumeric()).to_lowercase();
    let is = |l: &[&str]| l.contains(&w.as_str());
    Some(if is(&["fire", "burn", "burning", "burns", "flame", "flames", "incendiary", "heat"]) {
        ([255, 120, 50], "Icon Element Fire Colored.png")
    } else if is(&["electric", "electricity", "electrical", "electrocute", "electrocuted", "electrocution", "shock", "voltaic"]) {
        ([90, 170, 255], "Icon Element Electricity Colored.png")
    } else if is(&["ice", "cold", "freeze", "frozen", "freezing", "cryo", "frost"]) {
        ([140, 210, 255], "Icon Element Ice Colored.png")
    } else if is(&["poison", "poisoned", "toxic", "neurotoxin"]) {
        ([180, 120, 240], "Icon Element Poison Colored.png")
    } else if is(&["radiation", "radioactive", "irradiated"]) {
        ([200, 230, 60], "Icon Element Radiation Colored.png")
    } else if is(&["acid", "corrosive", "corrosion"]) {
        ([120, 220, 80], "Icon Element Acid Colored.png")
    } else if is(&["stun", "stuns", "stunned", "stunning"]) {
        ([240, 200, 60], "Icon Upgrade Stun Colored.png")
    } else if is(&["slow", "slowdown", "slowed", "slows"]) {
        ([120, 200, 220], "Icon Upgrade Slowdown Colored.png")
    } else if is(&["explosive", "explosion", "explosions", "explode", "explodes"]) {
        ([255, 150, 60], "Icon Damage Type Explosion RC.png")
    } else if is(&["kinetic"]) {
        ([200, 200, 210], "")
    } else {
        return None;
    })
}

/// Every `⟦icon⟧` name in a text.
pub fn icon_names(s: &str) -> impl Iterator<Item = &str> {
    s.split('⟦').skip(1).filter_map(|p| p.split_once('⟧').map(|x| x.0))
}

/// A text without its `⟦icon⟧` markers.
pub fn without_icons(s: &str) -> String {
    let mut out = String::new();
    for (i, p) in s.split('⟦').enumerate() {
        out.push_str(if i == 0 { p } else { p.split_once('⟧').map_or(p, |x| x.1) });
    }
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Sorts page titles into sections; drafts, sandboxes and old alpha notes are left out.
pub fn group_wiki(all: &[String], main: &[String], equip: &[String], creatures: &[String]) -> WikiIndex {
    let short = |t: &String| t.strip_prefix(WIKI_NS).unwrap_or(t).to_string();
    let junk = |t: &str| {
        let l = t.to_lowercase();
        l.contains("/wip") || l.contains("sandbox") || l.starts_with("template:") || l.starts_with("alpha ") || l.contains("closed alpha") || l == "main"
    };
    let pages: Vec<String> = all.iter().map(short).filter(|t| !junk(t)).collect();
    let has = |list: &[String], t: &String| list.iter().any(|x| short(x) == *t);
    let mut idx = WikiIndex::default();
    for t in pages {
        let section = if WIKI_CLASSES.contains(&t.as_str()) {
            &mut idx.classes
        } else if has(main, &t) {
            &mut idx.basics
        } else if has(equip, &t) {
            &mut idx.equipment
        } else if has(creatures, &t) {
            &mut idx.creatures
        } else {
            &mut idx.other
        };
        section.push(t);
    }
    let key = |t: &String| t.trim_start_matches(['"', '\'', '.']).to_lowercase();
    for v in [&mut idx.classes, &mut idx.basics, &mut idx.equipment, &mut idx.creatures, &mut idx.other] {
        v.sort_by_key(key);
    }
    idx
}

/// Web address of a wiki page title ("Rogue Core:Bio Booster Decks").
pub fn wiki_url(title: &str) -> String {
    let mut out = String::from("https://deeprockgalactic.wiki.gg/wiki/");
    for b in title.replace(' ', "_").bytes() {
        if b.is_ascii_alphanumeric() || b"-_.:/()',".contains(&b) {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

pub fn fetch_bytes(url: &str) -> Option<Vec<u8>> {
    let mut v = Vec::new();
    agent().get(url).call().ok()?.into_reader().take(20 << 20).read_to_end(&mut v).ok()?;
    Some(v)
}

/// Parsed `nxm://deeprockgalacticroguecore/mods/4/files/53?key=..&expires=..&user_id=..`
#[derive(Clone, Debug, PartialEq)]
pub struct NxmLink {
    pub mod_id: u32,
    pub file_id: u32,
    pub key: String,
    pub expires: String,
}

pub fn parse_nxm(url: &str) -> Option<NxmLink> {
    let rest = url.strip_prefix("nxm://")?;
    let (path, query) = rest.split_once('?').unwrap_or((rest, ""));
    let parts: Vec<&str> = path.trim_end_matches('/').split('/').collect();
    if parts.len() < 5 || !parts[0].eq_ignore_ascii_case(GAME_DOMAIN) || parts[1] != "mods" || parts[3] != "files" {
        return None;
    }
    let get = |k: &str| query.split('&').find_map(|kv| kv.strip_prefix(&format!("{k}="))).unwrap_or("").to_string();
    Some(NxmLink { mod_id: parts[2].parse().ok()?, file_id: parts[4].parse().ok()?, key: get("key"), expires: get("expires") })
}

pub fn html_unescape(t: &str) -> String {
    let mut out = t
        .replace("<br />", "\n")
        .replace("<br/>", "\n")
        .replace("<br>", "\n")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&#92;", "\\")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&nbsp;", " ");
    out = out.replace("&amp;", "&");
    out
}

/// Removes [tag=..] and [/tag] markup; keeps text and link targets readable.
pub fn strip_bbcode(t: &str) -> String {
    let t = html_unescape(t);
    let mut out = String::with_capacity(t.len());
    let mut chars = t.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '[' {
            let tag: String = chars.clone().take_while(|&x| x != ']' && x != '[' && x != '\n').collect();
            let looks_like_tag = tag.len() < 60
                && chars.clone().nth(tag.chars().count()) == Some(']')
                && tag.trim_start_matches('/').chars().next().map_or(false, |x| x.is_ascii_alphabetic() || x == '*');
            if looks_like_tag {
                for _ in 0..=tag.chars().count() {
                    chars.next();
                }
                if tag == "*" {
                    out.push_str("• ");
                } else if let Some(u) = tag.strip_prefix("url=") {
                    out.push_str(&format!("({u}) "));
                }
                continue;
            }
        }
        out.push(c);
    }
    let mut res = String::new();
    let mut blank = 0;
    for line in out.lines() {
        if line.trim().is_empty() {
            blank += 1;
            if blank > 1 {
                continue;
            }
        } else {
            blank = 0;
        }
        res.push_str(line.trim_end());
        res.push('\n');
    }
    res.trim().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn nxm_and_bbcode() {
        let l = parse_nxm("nxm://deeprockgalacticroguecore/mods/4/files/53?key=abc&expires=99&user_id=1").unwrap();
        assert_eq!((l.mod_id, l.file_id, l.key.as_str(), l.expires.as_str()), (4, 53, "abc", "99"));
        assert!(parse_nxm("nxm://skyrim/mods/4/files/53").is_none());
        assert_eq!(wiki_url("Rogue Core:\"Decker\" SMG"), "https://deeprockgalactic.wiki.gg/wiki/Rogue_Core:%22Decker%22_SMG");
        assert_eq!(patch_name("PATCH NOTES - RC: EA:03:04:00").as_deref(), Some("EA 03.04.00"));
        assert!(is_nexus_download("DeepRockTimer45-4-1-1780011301.zip", "DeepRockTimer45-4-1-1780011301.zip", "", 4));
        assert!(is_nexus_download("DeepRockTimer45-4-1-1780011301 (1).zip", "DeepRockTimer45-4-1-1780011301.zip", "", 4));
        assert!(!is_nexus_download("DeepRockTimer75-4-1-1780011316.zip", "DeepRockTimer45-4-1-1780011301.zip", "", 4));
        assert!(!is_nexus_download("DeepRockTimer45-4-1-1780011301.zip.crdownload", "", "", 4));
        assert!(is_nexus_download("Something-4-1-1.zip", "", "", 4));
        // Nexus's newer manual-download names.
        let n = "EventsProgressHUD V2 EN and CN 121 2 2026-11-21T07-15Z S2Mnoz5wy.zip";
        assert_eq!(parse_download_name(n), Some(("EventsProgressHUD V2 EN and CN".to_string(), 121)));
        assert_eq!(parse_download_name("Heat Crosshair 1.0.0 131 1.0.0 2026-10-05T19-35Z IYnqlcQwI (1).zip"), Some(("Heat Crosshair 1.0.0".to_string(), 131)));
        assert!(is_nexus_download(n, "EventsProgressHUD-121-2-1763709300.zip", "EventsProgressHUD V2 EN and CN", 121));
        assert!(!is_nexus_download(n, "", "Something else", 121));
        assert!(!is_nexus_download(n, "", "", 122));
        assert!(!is_nexus_download(&format!("{n}.crdownload"), "", "", 121));
        // Update detection.
        assert_eq!(version_in_name("WorkbenchFullControlV2.3_P.pak").as_deref(), Some("2.3"));
        assert_eq!(version_in_name("HeatCrosshair-1.0.0_P.pak").as_deref(), Some("1.0.0"));
        assert_eq!(version_in_name("BringBackGrapplingHook_v1_P.pak").as_deref(), Some("1"));
        assert_eq!(version_in_name("ModHub_P.pak"), None);
        assert_eq!(norm_version("v2.30"), "2.30");
        assert_eq!(norm_version("2.3.0"), "2.3");
        let f = |id, ver: &str, cat: &str, date, group| NexusFile { id, name: String::new(), version: ver.into(), category: cat.into(), size: 0, description: String::new(), date, group, uri: String::new() };
        let files = vec![f(289, "2", "OLD_VERSION", 10, 7), f(292, "2.2", "OLD_VERSION", 20, 7), f(297, "2.3", "MAIN", 30, 7), f(300, "1", "MAIN", 40, 8)];
        assert_eq!(pending_update(&files, Some(292), &[]).map(|x| x.id), Some(297));
        assert_eq!(pending_update(&files, Some(297), &[]).map(|x| x.id), None);
        assert_eq!(pending_update(&files, None, &["WorkbenchFullControlV2.3_P.pak".into()]).map(|x| x.id), Some(300));
        assert_eq!(pending_update(&files[..3], None, &["WorkbenchFullControlV2.3_P.pak".into()]).map(|x| x.id), None);
        assert_eq!(pending_update(&files[..3], None, &["ModHub_P.pak".into()]).map(|x| x.id), None);
        assert_eq!(patch_name("HOT FIX: RC:EA:03.00.01").as_deref(), Some("EA 03.00.01"));
        assert_eq!(patch_name("Rogue Core’s FREE WEEKEND is here"), None);
        let p = |v: &[&str]| v.iter().map(|x| format!("{WIKI_NS}{x}")).collect::<Vec<_>>();
        let files: Vec<String> = ["File:Icon Flare Gun Simple.png", "File:Icon Flare.png", "File:Icon Bolt-Tec \"Decker\" SMG Simple.png", "File:Corespawn Bruiser.png", "File:Icon LOK-1 Simple.png"].map(String::from).to_vec();
        assert_eq!(pick_icon("Flare", &files).map(String::as_str), Some("File:Icon Flare.png"));
        assert_eq!(pick_icon("Flare Gun", &files).map(String::as_str), Some("File:Icon Flare Gun Simple.png"));
        assert_eq!(pick_icon("\"Decker\" SMG", &files).map(String::as_str), Some("File:Icon Bolt-Tec \"Decker\" SMG Simple.png"));
        assert_eq!(pick_icon("Core Spawn Bruiser", &files).map(String::as_str), Some("File:Corespawn Bruiser.png"));
        assert_eq!(pick_icon("LOK-1 Smart Rifle", &files).map(String::as_str), Some("File:Icon LOK-1 Simple.png"));
        assert_eq!(pick_icon("Combat Pickaxe", &files), None);
        let art: Vec<String> = ["GearGraphic_DuelMachinePistols_DMP_MK_II.png", "GearGraphic_LOK-1.png", "GearGraphic_MachinePistol_BXE_C.png"].map(String::from).to_vec();
        assert_eq!(pick_gear_art("Beltstrom CMP-60", "Machine_Pistol_Render_(Transparent).png", &art), "GearGraphic_MachinePistol_BXE_C.png");
        assert_eq!(pick_gear_art("LOK-1 Smart Rifle", "RC_LOK-1_Smart_Rifle.png", &art), "GearGraphic_LOK-1.png");
        assert_eq!(pick_gear_art("Trident D.E.S", "RC_Trident_C.png", &art), "RC_Trident_C.png");
        let a = parse_wikitext("Boom", "{{Stub}}\n{{equipment infobox\n| name = X\n| image = [[File:A b.png]]\n| type = Grenade\n}}\n{{Equipment stats\n| custom1 name = Bomblets\n| custom1 = 9\n| bonus = 25%\n| bonus type = Weakpoint Damage\n}}\n{{Quote|Hi [[Rogue Core:Foo|there]].|Desc}}\nThe '''{{PAGENAME}}''' is <br>big.\n\n== Combat ==\n* one {{RogueCore Icon|x}}\n== Upgrades ==\n{|{| class=\"w\"\n! U\n|-\n| style=\"x\" | <span style=\"color:#2ae686>+30%</span>{{I|a|b}} Rate of Fire\n| note\n|}\n== Gallery ==\n<gallery>\nFile:z.png|z\n</gallery>\n");
        assert_eq!(a.image.as_deref(), Some("https://deeprockgalactic.wiki.gg/wiki/Special:FilePath/A_b.png"));
        assert_eq!(a.facts, vec![("type".into(), "Grenade".into()), ("Bomblets".into(), "9".into()), ("Weakpoint Damage".into(), "25%".into())]);
        assert_eq!(a.quote.as_deref(), Some("Hi there."));
        assert_eq!(a.blocks, vec![WikiBlock::Text("The Boom is big.".into()), WikiBlock::Heading("Combat".into()), WikiBlock::Bullet("one ⟦x⟧".into()),
                WikiBlock::Heading("Upgrades".into()),
                WikiBlock::Table(vec![vec!["U".into()], vec!["+30% Rate of Fire".into(), "note".into()]]),
                WikiBlock::Heading("Gallery".into()),
                WikiBlock::Images(vec![("https://deeprockgalactic.wiki.gg/wiki/Special:FilePath/z.png".into(), "z".into())]),
            ]
        );
        assert_eq!(without_icons("a ⟦x⟧ b"), "a b");
        assert_eq!(icon_names("⟦x⟧ b ⟦y z⟧").collect::<Vec<_>>(), ["x", "y z"]);
        // With CMM_LIVE=1 this also checks the live wiki.
        if std::env::var("CMM_LIVE").is_ok() {
            let live = wiki_index().unwrap();
            println!("classes={:?}\nbasics={}\nequipment={}\ncreatures={}\nother={:?}", live.classes, live.basics.len(), live.equipment.len(), live.creatures.len(), live.other);
            assert_eq!(live.classes.len(), 5);
            assert!(live.equipment.len() > 30 && live.creatures.len() > 15);
            let missing: Vec<&String> = live.equipment.iter().chain(&live.creatures).filter(|p| !live.icons.contains_key(*p)).collect();
            println!("icons={} missing={missing:?}", live.icons.len());
            for p in ["Trident D.E.S", "\"Decker\" SMG", "Core Spawn Bruiser"] {
                println!("{p} -> {:?}", live.icons.get(p));
            }
        }
        let idx = group_wiki(&p(&["Falconer", "Missions", "\"Decker\" SMG", "Boomtick", "Cave Vine", "Core Spawn/wip", "Alpha 3", "Main"]), &p(&["Missions", "Falconer"]), &p(&["\"Decker\" SMG"]), &p(&["Boomtick"]));
        assert_eq!((idx.classes, idx.basics, idx.equipment, idx.creatures, idx.other), (vec!["Falconer".into()], vec!["Missions".into()], vec!["\"Decker\" SMG".into()], vec!["Boomtick".into()], vec!["Cave Vine".to_string()]));
        assert_eq!(strip_bbcode("[size=4][b]Hi[/b][/size] [1] x&#92;y"), "Hi [1] x\\y");
    }
}
