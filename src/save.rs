//! Editing the game's own save (…\RogueCore\Saved\SaveGames\<SteamID>_Player.sav).
//! The save is read and written with `uesave` (it round-trips this game's save byte for byte).
//! The game data below was read from the game's own assets (see MECHANICS.md for where).
use crate::ui::t;
use serde_json::Value;
use std::fs;
use std::path::{Path, PathBuf};

/// The five playable classes: savegame ID (from Character/Reclaimers/<Name>ID) and name.
pub const CLASSES: [(&str, &str); 5] = [
    ("c5029a20-4015-eb3f-cbb4-1086dd2d1287", "Falconer"),
    ("04c072b6-407e-b099-2da3-9983de1de6f3", "Spotter"),
    ("c2852108-4dc7-d997-14bb-06aaf7989b38", "Retcon"),
    ("6ae2429b-455c-178c-cc28-c691d4b87219", "Guardian"),
    ("0d653920-4527-aa3c-b3bc-6480c4e5b5c3", "Slicer"),
];

/// XP from level n to n+1 (GD_CharacterSettings.CharacterXPLevels); the last value repeats.
const XP_LEVELS: [u64; 20] = [2000, 3000, 4000, 4500, 5000, 5500, 6000, 6500, 7000, 7500, 8000, 8500, 9000, 9500, 10000, 11000, 12000, 13000, 14000, 15000];
/// Highest level per number of ascensions (GD_CharacterSettings.AscensionMaxLevels).
const ASCENSION_MAX: [u32; 16] = [15, 15, 15, 18, 18, 18, 21, 21, 21, 24, 24, 24, 27, 27, 27, 30];

/// Node indices of the enhancement tree (RewardTree_ClosedAlpha_ver4-CheapGates) and its 3 locks.
pub const ENHANCEMENT_NODES: [i32; 92] = [
    0, 1, 2, 3, 4, 6, 7, 8, 9, 10, 11, 12, 14, 15, 19, 20, 21, 22, 23, 25, 27, 28, 29, 30, 31, 33, 34, 35, 36, 37, 38, 39, 40, 42, 44, 45, 46, 47, 48, 49, 51, 52, 53, 54, 55, 56, 57, 58, 59, 60, 62, 63, 64, 66, 67, 68, 69, 70, 71, 72,
    73, 75, 77, 78, 80, 81, 83, 85, 86, 87, 88, 89, 90, 91, 94, 96, 97, 98, 99, 100, 103, 104, 105, 106, 107, 109, 110, 111, 112, 114, 115, 116,
];
const ENHANCEMENT_LOCKS: [i32; 3] = [0, 1, 2];

/// The two cosmetic sheets (GameElements/CosmeticSheets/RT_Sheet1, RT_Sheet2): GUID bytes and node indices.
pub const SHEETS: [([u8; 16], &[i32]); 2] = [
    (
        [0xac, 0x51, 0x79, 0x18, 0x17, 0x43, 0x40, 0x42, 0x8d, 0x4d, 0x43, 0xac, 0xa2, 0x6d, 0xf1, 0x87],
        &[
            0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20, 21, 22, 23, 24, 25, 26, 27, 28, 29, 30, 31, 32, 33, 34, 35, 36, 37, 38, 39, 40, 41, 42, 43, 44, 45, 46, 47, 48, 49, 50, 51, 52, 53, 55, 56, 57, 58, 59, 60, 61, 62,
            63, 64, 65, 66, 67, 68, 69, 70, 74, 75, 76, 77, 78, 79, 80, 81, 82, 83, 84, 85, 86, 87, 88, 89, 90, 91, 92, 93,
        ],
    ),
    (
        [0x3f, 0xae, 0x9d, 0x5f, 0x59, 0x51, 0x97, 0x4d, 0x96, 0xef, 0x1e, 0x02, 0x61, 0xb3, 0x9b, 0xa3],
        &[
            0, 1, 2, 3, 4, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 21, 22, 23, 24, 25, 26, 29, 30, 31, 32, 33, 34, 35, 36, 37, 38, 39, 40, 41, 43, 44, 45, 46, 47, 48, 49, 55, 56, 57, 58, 59, 60, 61, 62, 63, 64, 65, 66, 67, 68, 69, 70,
            71, 74, 76, 77, 79, 80, 81, 82, 83, 84, 85, 87, 88, 89, 91, 92, 94, 95, 96, 97, 98, 100, 101, 102, 103, 104, 105, 106, 107, 108,
        ],
    ),
];

/// XP needed (counted from 0) to reach `level`.
pub fn xp_for_level(level: u32) -> u64 {
    (0..level.saturating_sub(1) as usize).map(|i| XP_LEVELS[i.min(XP_LEVELS.len() - 1)]).sum()
}

pub fn level_for_xp(xp: u64) -> u32 {
    let mut l = 1;
    while xp_for_level(l + 1) <= xp && l < 100 {
        l += 1;
    }
    l
}

pub fn max_level(ascensions: u32) -> u32 {
    ASCENSION_MAX[(ascensions as usize).min(ASCENSION_MAX.len() - 1)]
}

/// One class's progress in the save.
#[derive(Clone, Debug)]
pub struct Class {
    pub name: &'static str,
    pub xp: u64,
    pub ascensions: u32,
}

/// What the editor shows and changes.
#[derive(Clone, Debug)]
pub struct Summary {
    pub path: PathBuf,
    pub classes: Vec<Class>,
    pub enhancements: usize,
    /// Nodes bought per cosmetic sheet (None: the save has no cosmetic data yet).
    pub cosmetics: Option<[usize; 2]>,
}

/// What to change.
#[derive(Clone, Debug, Default)]
pub struct Plan {
    pub all_cosmetics: bool,
    pub all_enhancements: bool,
    /// New level per class (same order as `Summary::classes`); None leaves it.
    pub levels: Vec<Option<u32>>,
}

/// The player's save in the game folder: the newest `<digits>_Player.sav`.
pub fn find(game_dir: &str) -> Option<PathBuf> {
    let dir = Path::new(game_dir).join("RogueCore").join("Saved").join("SaveGames");
    fs::read_dir(dir)
        .ok()?
        .flatten()
        .filter(|e| {
            let n = e.file_name().to_string_lossy().to_string();
            n.strip_suffix("_Player.sav").is_some_and(|id| !id.is_empty() && id.chars().all(|c| c.is_ascii_digit()))
        })
        .max_by_key(|e| e.metadata().and_then(|m| m.modified()).ok())
        .map(|e| e.path())
}

fn read(path: &Path) -> Result<uesave::Save, String> {
    let bytes = fs::read(path).map_err(|e| e.to_string())?;
    uesave::Save::read(&mut std::io::Cursor::new(bytes)).map_err(|e| crate::tf!("Spielstand nicht lesbar: {}", "Can't read the save: {}", e))
}

fn to_bytes(save: &uesave::Save) -> Result<Vec<u8>, String> {
    let mut out = Vec::new();
    save.write(&mut out).map_err(|e| e.to_string())?;
    Ok(out)
}

/// The save as JSON, for reading values (uesave writes keys as "<Name>_<index>").
fn as_json(save: &uesave::Save) -> Result<Value, String> {
    serde_json::to_value(save).map_err(|e| e.to_string())
}

fn props(v: &Value) -> &Value {
    &v["root"]["properties"]
}

pub fn load(path: &Path) -> Result<Summary, String> {
    summarize(path, &as_json(&read(path)?)?)
}

fn summarize(path: &Path, v: &Value) -> Result<Summary, String> {
    let p = props(v);
    let chars = p["CharacterSaves_0"].as_array().ok_or(t("Keine Charakterdaten im Spielstand.", "No character data in the save."))?;
    let classes = CLASSES
        .iter()
        .map(|(id, name)| {
            let c = chars.iter().find(|c| c["SavegameID_0"].as_str() == Some(id));
            Class {
                name,
                xp: c.and_then(|c| c["XP_0"].as_u64()).unwrap_or(0),
                ascensions: c.and_then(|c| c["TimesAscended_0"].as_u64()).unwrap_or(0) as u32,
            }
        })
        .collect();
    let bought = p["EnhancementsTreeSave_0"]["NodesBought_0"].as_array().map(|a| a.len()).unwrap_or(0);
    let cosmetics = raw_bytes(&p["CosmeticTreeSaves_0"]).and_then(|b| parse_trees(&b).ok()).map(|trees| {
        let n = |g: &[u8; 16]| trees.iter().find(|tr| &tr.guid == g).map_or(0, |tr| tr.nodes.len());
        [n(&SHEETS[0].0), n(&SHEETS[1].0)]
    });
    Ok(Summary { path: path.to_path_buf(), classes, enhancements: bought, cosmetics })
}

fn raw_bytes(v: &Value) -> Option<Vec<u8>> {
    v.as_array()?.iter().map(|x| x.as_u64().filter(|&b| b < 256).map(|b| b as u8)).collect()
}

/// One entry of the cosmetic tree map (the save keeps it in the game's own binary layout).
#[derive(Debug, PartialEq)]
struct Tree {
    guid: [u8; 16],
    nodes: Vec<i32>,
    locks: Vec<i32>,
}

struct Reader<'a>(&'a [u8], usize);

impl Reader<'_> {
    fn take(&mut self, n: usize) -> Result<&[u8], String> {
        let s = self.0.get(self.1..self.1 + n).ok_or("unexpected end")?;
        self.1 += n;
        Ok(s)
    }
    fn i32(&mut self) -> Result<i32, String> {
        Ok(i32::from_le_bytes(self.take(4)?.try_into().unwrap()))
    }
    fn string(&mut self) -> Result<String, String> {
        let n = self.i32()?;
        if !(1..=256).contains(&n) {
            return Err("bad string".into());
        }
        let s = self.take(n as usize)?;
        Ok(String::from_utf8_lossy(&s[..s.len() - 1]).into())
    }
}

/// Reads `TMap<FGuid, RewardTreeSave>`: removed, count, then per entry a GUID and the
/// properties NodesBought / LocksUnlocked (sets of ints) up to "None".
fn parse_trees(b: &[u8]) -> Result<Vec<Tree>, String> {
    let mut r = Reader(b, 0);
    if r.i32()? != 0 {
        return Err("removed entries".into());
    }
    let count = r.i32()?;
    let mut out = Vec::new();
    for _ in 0..count {
        let guid: [u8; 16] = r.take(16)?.try_into().unwrap();
        let (mut nodes, mut locks) = (Vec::new(), Vec::new());
        loop {
            let name = r.string()?;
            if name == "None" {
                break;
            }
            if r.string()? != "SetProperty" || r.i32()? != 1 || r.string()? != "IntProperty" || r.i32()? != 0 {
                return Err(format!("unexpected property {name}"));
            }
            let size = r.i32()?;
            r.take(1)?;
            let (removed, n) = (r.i32()?, r.i32()?);
            if removed != 0 || size != 8 + 4 * n {
                return Err(format!("unexpected set {name}"));
            }
            let items: Vec<i32> = (0..n).map(|_| r.i32()).collect::<Result<_, _>>()?;
            match name.as_str() {
                "NodesBought" => nodes = items,
                "LocksUnlocked" => locks = items,
                _ => return Err(format!("unknown property {name}")),
            }
        }
        out.push(Tree { guid, nodes, locks });
    }
    if r.1 != b.len() {
        return Err("trailing data".into());
    }
    Ok(out)
}

fn write_trees(trees: &[Tree]) -> Vec<u8> {
    fn string(o: &mut Vec<u8>, s: &str) {
        o.extend((s.len() as i32 + 1).to_le_bytes());
        o.extend(s.as_bytes());
        o.push(0);
    }
    let mut o = Vec::new();
    o.extend(0i32.to_le_bytes());
    o.extend((trees.len() as i32).to_le_bytes());
    for tr in trees {
        o.extend(tr.guid);
        for (name, items) in [("NodesBought", &tr.nodes), ("LocksUnlocked", &tr.locks)] {
            string(&mut o, name);
            string(&mut o, "SetProperty");
            o.extend(1i32.to_le_bytes());
            string(&mut o, "IntProperty");
            o.extend(0i32.to_le_bytes());
            o.extend((8 + 4 * items.len() as i32).to_le_bytes());
            o.push(0);
            o.extend(0i32.to_le_bytes());
            o.extend((items.len() as i32).to_le_bytes());
            for i in items {
                o.extend(i.to_le_bytes());
            }
        }
        string(&mut o, "None");
    }
    o
}

use uesave::{Properties, Property, PropertyKey, StructValue, ValueVec};

fn field<'a>(props: &'a mut Properties, name: &str) -> Option<&'a mut Property> {
    props.0.get_mut(&PropertyKey(0, name.into()))
}

fn int_of(p: Option<&mut Property>) -> Option<i64> {
    match p? {
        Property::Int(v) => Some(*v as i64),
        Property::UInt32(v) => Some(*v as i64),
        Property::Int64(v) => Some(*v),
        _ => None,
    }
}

fn set_int(p: &mut Property, value: i64) {
    match p {
        Property::Int(v) => *v = value as i32,
        Property::UInt32(v) => *v = value as u32,
        Property::Int64(v) => *v = value,
        _ => {}
    }
}

/// Replaces the ints of an Array or Set property of ints; false when it isn't one.
fn set_ints(p: Option<&mut Property>, items: &[i32]) -> bool {
    match p {
        Some(Property::Array(ValueVec::Int(v)) | Property::Set(ValueVec::Int(v))) => {
            *v = items.to_vec();
            true
        }
        _ => false,
    }
}

/// Applies `plan` to the save, touching only the fields it names.
fn apply(save: &mut uesave::Save, plan: &Plan) -> Result<(), String> {
    let p = &mut save.root.properties;
    let no_chars = || t("Keine Charakterdaten im Spielstand.", "No character data in the save.").to_string();
    if plan.levels.iter().any(Option::is_some) {
        let Some(Property::Array(ValueVec::Struct(chars))) = field(p, "CharacterSaves") else { return Err(no_chars()) };
        for ((id, _), level) in CLASSES.iter().zip(&plan.levels) {
            let Some(level) = level else { continue };
            for c in chars.iter_mut() {
                let StructValue::Struct(c) = c else { continue };
                let is_class = matches!(field(c, "SavegameID"), Some(Property::Struct(StructValue::Guid(g))) if g.to_string().eq_ignore_ascii_case(id));
                if !is_class {
                    continue;
                }
                let asc = int_of(field(c, "TimesAscended")).unwrap_or(0) as u32;
                let xp = xp_for_level((*level).clamp(1, max_level(asc))) as i64;
                field(c, "XP").map(|x| set_int(x, xp)).ok_or_else(no_chars)?;
            }
        }
    }
    if plan.all_enhancements {
        let no_tree = || t("Der Spielstand hat noch keinen Verbesserungsbaum – öffne ihn einmal im Spiel.", "The save has no enhancement tree yet – open it once in the game.").to_string();
        let Some(Property::Struct(StructValue::Struct(tree))) = field(p, "EnhancementsTreeSave") else { return Err(no_tree()) };
        if !set_ints(field(tree, "NodesBought"), &ENHANCEMENT_NODES) || !set_ints(field(tree, "LocksUnlocked"), &ENHANCEMENT_LOCKS) {
            return Err(no_tree());
        }
    }
    if plan.all_cosmetics {
        let Some(Property::Raw(raw)) = field(p, "CosmeticTreeSaves") else {
            return Err(t("Der Spielstand hat noch keine Kosmetik-Daten – kaufe einmal etwas im Kosmetik-Menü.", "The save has no cosmetics data yet – buy something in the cosmetics menu once.").into());
        };
        let mut trees = parse_trees(raw).map_err(|e| crate::tf!("Kosmetik-Daten unbekannt ({}) – nichts geändert.", "Unknown cosmetics data ({}) – nothing changed.", e))?;
        for (guid, nodes) in SHEETS {
            match trees.iter_mut().find(|tr| tr.guid == guid) {
                Some(tr) => tr.nodes = nodes.to_vec(),
                None => trees.push(Tree { guid, nodes: nodes.to_vec(), locks: Vec::new() }),
            }
        }
        *raw = write_trees(&trees);
    }
    Ok(())
}

/// Saves a copy of the save next to the app's data, applies `plan`, writes atomically and reads
/// the result back; if that fails the original is put back. Returns the backup's path.
pub fn write(path: &Path, backup_dir: &Path, plan: &Plan) -> Result<PathBuf, String> {
    if game_running() {
        return Err(t("Das Spiel läuft noch – bitte erst beenden, sonst überschreibt es den Spielstand.", "The game is still running – close it first, or it overwrites the save.").into());
    }
    let original = fs::read(path).map_err(|e| e.to_string())?;
    let mut save = read(path)?;
    apply(&mut save, plan)?;
    let bytes = to_bytes(&save)?;
    fs::create_dir_all(backup_dir).map_err(|e| e.to_string())?;
    let name = path.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
    let backup = backup_dir.join(format!("{name}-{}.sav", crate::library::now()));
    fs::write(&backup, &original).map_err(|e| e.to_string())?;
    let tmp = path.with_extension("sav.tmp");
    fs::write(&tmp, &bytes).map_err(|e| e.to_string())?;
    fs::rename(&tmp, path).map_err(|e| e.to_string())?;
    if let Err(e) = read(path) {
        let _ = fs::write(path, &original);
        return Err(crate::tf!("Geschriebener Spielstand war fehlerhaft, Original zurückgelegt: {}", "The written save was broken, the original is back: {}", e));
    }
    Ok(backup)
}

/// Puts a backup made by `write` back in place.
pub fn restore(backup: &Path, path: &Path) -> Result<(), String> {
    if game_running() {
        return Err(t("Das Spiel läuft noch – bitte erst beenden.", "The game is still running – close it first.").into());
    }
    read(backup)?;
    fs::copy(backup, path).map(|_| ()).map_err(|e| e.to_string())
}

/// Save backups, newest first.
pub fn backups(dir: &Path) -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = fs::read_dir(dir).into_iter().flatten().flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|x| x == "sav")).collect();
    v.sort();
    v.reverse();
    v
}

fn game_running() -> bool {
    let out = crate::library::quiet("tasklist").args(["/FI", "IMAGENAME eq RogueCore-Win64-Shipping.exe", "/NH"]).output();
    out.map(|o| String::from_utf8_lossy(&o.stdout).contains("RogueCore-Win64-Shipping")).unwrap_or(false)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn levels_and_trees() {
        assert_eq!(xp_for_level(1), 0);
        assert_eq!(xp_for_level(2), 2000);
        assert_eq!(level_for_xp(107524), 17);
        assert_eq!(max_level(3), 18);
        let trees = vec![Tree { guid: SHEETS[0].0, nodes: vec![1, 2, 3], locks: vec![] }, Tree { guid: SHEETS[1].0, nodes: vec![], locks: vec![4] }];
        assert_eq!(parse_trees(&write_trees(&trees)).unwrap(), trees);
    }

    /// With a copy of a real save in target/sav/player.sav: it round-trips, and every change reads back.
    #[test]
    fn real_save() {
        let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("target").join("sav").join("player.sav");
        let Ok(original) = fs::read(&src) else { return };
        let mut save = read(&src).unwrap();
        assert_eq!(to_bytes(&save).unwrap(), original, "untouched save must write back identically");
        let raw = raw_bytes(&props(&as_json(&save).unwrap())["CosmeticTreeSaves_0"]).unwrap();
        assert_eq!(write_trees(&parse_trees(&raw).unwrap()), raw, "cosmetic data must round-trip");
        let before = load(&src).unwrap();
        let plan = Plan { all_cosmetics: true, all_enhancements: true, levels: vec![Some(15), None, None, None, Some(99)] };
        apply(&mut save, &plan).unwrap();
        let dir = std::env::temp_dir().join(format!("cmm-save-{}", crate::library::now()));
        fs::create_dir_all(&dir).unwrap();
        let out = dir.join("test_Player.sav");
        fs::write(&out, to_bytes(&save).unwrap()).unwrap();
        let s = load(&out).unwrap();
        assert_eq!(s.classes[1].xp, before.classes[1].xp, "classes without a new level keep their XP");
        assert_eq!(s.enhancements, 92);
        assert_eq!(s.cosmetics, Some([90, 90]));
        assert_eq!(level_for_xp(s.classes[0].xp), 15);
        assert_eq!(level_for_xp(s.classes[4].xp), max_level(s.classes[4].ascensions));
        let _ = fs::remove_dir_all(dir);
    }
}
