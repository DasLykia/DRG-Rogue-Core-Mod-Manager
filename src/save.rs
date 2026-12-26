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

/// The two cosmetic sheets (GameElements/CosmeticSheets/RT_Sheet1, RT_Sheet2): GUID bytes and nodes.
pub const SHEETS: [([u8; 16], &[crate::cosmetics::Node]); 2] = [
    ([0xac, 0x51, 0x79, 0x18, 0x17, 0x43, 0x40, 0x42, 0x8d, 0x4d, 0x43, 0xac, 0xa2, 0x6d, 0xf1, 0x87], crate::cosmetics::SHEET1),
    ([0x3f, 0xae, 0x9d, 0x5f, 0x59, 0x51, 0x97, 0x4d, 0x96, 0xef, 0x1e, 0x02, 0x61, 0xb3, 0x9b, 0xa3], crate::cosmetics::SHEET2),
];

/// Merits (GameElements/Resources/RES_Merit).
const MERIT_ID: &str = "63aa83bb-434b-8d5d-4824-59b668a907b7";

/// Enhancement chips (GameElements/Resources/Currencies/RES_Chips).
const CHIPS_ID: &str = "b97a97f0-4de3-d2ca-9a97-44a436d0b17e";

/// The trophy wall's biomes, by the save's BiomeIndex (the order of BiomeRewards in
/// GameElements/TrophyWall/TrophySheet_Gatekeepers).
pub const BIOMES: [&str; 10] = ["Dense Biozone", "Radioactive Exclusion Zone", "Sandblasted Corridors", "Azure Weald", "Magma Core", "Fungus Bogs", "Salt Pits", "Glacial Strata", "Hollow Bough", "Crystalline Caverns"];
/// The four bosses: savegame ID (from Enemies/…/ID_*) and name.
pub const BOSSES: [(&str, &str); 4] = [
    ("a137ac09-45ec-277a-1ffd-8982b4798fb3", "Gotoorak"),
    ("7473ac48-425f-e122-aad7-97bb44cb9559", "Bastion"),
    ("8651cff6-4c6c-44e1-2a45-6b9032ce9912", "Rafkan Rammer"),
    ("c3065bb7-4c95-7e8b-400a-f98e583a14ae", "Bullet Hell"),
];
/// Trophy wall bonuses: claimed trophies needed and the stat it raises (MilestoneRewards).
pub const TROPHY_BONUSES: [(usize, &str, &str); 13] = [
    (2, "Leben", "Health"),
    (4, "Krit-Chance", "Crit chance"),
    (6, "Rüstung", "Armor"),
    (8, "Tragkraft", "Carry capacity"),
    (10, "Leben", "Health"),
    (13, "Max. Munition", "Max ammo"),
    (16, "Power-Angriff", "Power attack"),
    (19, "XP-Rate", "XP rate"),
    (22, "Rüstung", "Armor"),
    (26, "Tragkraft", "Carry capacity"),
    (30, "Krit-Chance", "Crit chance"),
    (35, "Leben", "Health"),
    (40, "XP-Rate", "XP rate"),
];

/// Every node id of a cosmetic sheet.
pub fn sheet_ids(sheet: usize) -> Vec<i32> {
    SHEETS[sheet].1.iter().map(|n| n.0).collect()
}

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
    /// Enhancement tree node ids bought.
    pub enhancements: Vec<i32>,
    /// Node ids bought per cosmetic sheet (None: the save has no cosmetic data yet).
    pub cosmetics: Option<[Vec<i32>; 2]>,
    /// None: the save has no merit entry.
    pub merits: Option<u64>,
    /// Enhancement chips; None: the save has no entry for them yet.
    pub chips: Option<u64>,
    /// Claimed trophies as (BiomeIndex, boss savegame ID); None: no trophy wall yet.
    pub trophies: Option<Vec<(i64, String)>>,
}

/// What to change.
#[derive(Clone, Debug, Default)]
pub struct Plan {
    /// Exactly these cosmetic nodes per sheet; None leaves them.
    pub cosmetics: Option<[Vec<i32>; 2]>,
    pub all_enhancements: bool,
    /// Exactly these enhancement nodes (when not all); None leaves them.
    pub enh_nodes: Option<Vec<i32>>,
    /// New level per class (same order as `Summary::classes`); None leaves it.
    pub levels: Vec<Option<u32>>,
    /// New number of ascensions per class; None leaves it.
    pub ascensions: Vec<Option<u32>>,
    pub merits: Option<u64>,
    pub chips: Option<u64>,
    /// Exactly these trophies claimed; None leaves the trophy wall.
    pub trophies: Option<Vec<(i64, String)>>,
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
    let bought: Vec<i32> = p["EnhancementsTreeSave_0"]["NodesBought_0"].as_array().map(|a| a.iter().filter_map(|x| x.as_i64()).map(|x| x as i32).collect()).unwrap_or_default();
    let cosmetics = raw_bytes(&p["CosmeticTreeSaves_0"]).and_then(|b| parse_trees(&b).ok()).map(|trees| {
        let n = |g: &[u8; 16]| trees.iter().find(|tr| &tr.guid == g).map_or(Vec::new(), |tr| tr.nodes.clone());
        [n(&SHEETS[0].0), n(&SHEETS[1].0)]
    });
    let resource = |id: &str| {
        p["Resources_0"]["OwnedResources_0"]["OwnedResources_0"].as_array().and_then(|a| a.iter().find(|r| r["SavegameID_0"].as_str() == Some(id))).and_then(|r| r["Amount_0"].as_f64()).map(|a| a as u64)
    };
    let trophies = p["TrophyWallSave_0"]["Biomes_0"].as_array().map(|biomes| {
        biomes
            .iter()
            .flat_map(|b| {
                let idx = b["BiomeIndex_0"].as_i64().unwrap_or(-1);
                b["Bosses_0"].as_array().cloned().unwrap_or_default().into_iter().filter(|x| x["ClaimedCount_0"].as_i64().unwrap_or(0) > 0).map(move |x| (idx, x["BossID_0"].as_str().unwrap_or("").to_lowercase()))
            })
            .collect()
    });
    Ok(Summary { path: path.to_path_buf(), classes, enhancements: bought, cosmetics, merits: resource(MERIT_ID), chips: resource(CHIPS_ID), trophies })
}

/// One finished run from the game's own run history (RunHistory in the save).
#[derive(Clone, Debug, Default)]
pub struct Run {
    pub date: String,
    pub success: bool,
    pub stages: i64,
    pub secs: i64,
    pub class: String,
    /// Everyone in the run with their own numbers; `me` marks the save's owner.
    pub players: Vec<Player>,
    pub difficulty: String,
    pub hazard: String,
    pub depth: String,
    /// The save owner's own numbers (each player's are in `players`).
    pub kills: i64,
    pub deaths: i64,
    pub damage: f64,
    pub cause: String,
    pub cooper_kills: i64,
    pub cooper_damage: f64,
    /// Damage the player dealt per damage type and per enemy, largest first.
    pub by_type: Vec<(String, f64)>,
    pub enemies: Vec<(String, f64)>,
}

#[derive(Clone, Debug, Default)]
pub struct Player {
    pub name: String,
    pub class: String,
    pub me: bool,
    pub level: i64,
    pub kills: i64,
    pub deaths: i64,
    pub revived: i64,
    pub minerals: f64,
    pub damage: f64,
    pub healed: f64,
    pub cause: String,
}

fn s_of(v: &Value) -> String {
    v.as_str().unwrap_or("").to_string()
}

/// "ERunHazard::Hazard2" → "Hazard 2".
fn enum_label(v: &Value) -> String {
    let s = v.as_str().unwrap_or("");
    let s = s.rsplit("::").next().unwrap_or(s);
    let i = s.find(|c: char| c.is_ascii_digit()).unwrap_or(s.len());
    format!("{} {}", &s[..i], &s[i..]).trim().to_string()
}

/// The runs in the save, newest first.
pub fn runs(path: &Path) -> Result<Vec<Run>, String> {
    Ok(runs_of(&as_json(&read(path)?)?))
}

fn runs_of(v: &Value) -> Vec<Run> {
    let entries = props(v)["RunHistory_0"]["Entries_0"].as_array().cloned().unwrap_or_default();
    let mut out: Vec<Run> = entries
        .iter()
        .map(|e| {
            let sh = &e["SharedInfo_0"];
            let me = sh["LocalCharacterId_0"].clone();
            let stats = sh["BasicCharacterStats_0"].as_array().and_then(|a| a.iter().find(|s| s["PlayerId_0"] == me)).cloned().unwrap_or_default();
            let builds = e["Characters_0"]["BuildData_0"].as_array().cloned().unwrap_or_default();
            let class_id = builds.iter().find(|b| b["PlayerId_0"] == me).and_then(|b| b["PlayerCharacterID_0"].as_str()).unwrap_or("");
            let mut by_type = std::collections::BTreeMap::<String, f64>::new();
            let mut enemies = std::collections::BTreeMap::<String, f64>::new();
            let dmg = e["DamageCollection_0"]["DamageData_0"].as_array().and_then(|a| a.iter().find(|d| d["PlayerId_0"] == me)).cloned().unwrap_or_default();
            for en in dmg["EnemyDamage_0"].as_array().into_iter().flatten() {
                let name = crate::cosmetics::label(en["Name_0"].as_str().unwrap_or(""));
                for p in en["DamageTakenPartitions_0"].as_array().into_iter().flatten() {
                    let d = p["Damage_0"]["Damage_0"].as_f64().unwrap_or(0.0);
                    *by_type.entry(crate::cosmetics::label(p["DamageType_0"].as_str().unwrap_or(""))).or_default() += d;
                    if !name.is_empty() {
                        *enemies.entry(name.clone()).or_default() += d;
                    }
                }
            }
            let sorted = |m: std::collections::BTreeMap<String, f64>| {
                let mut v: Vec<(String, f64)> = m.into_iter().filter(|x| x.1 > 0.0).collect();
                v.sort_by(|a, b| b.1.total_cmp(&a.1));
                v
            };
            let info = &e["RunInfo_0"];
            let i = |v: &Value| v.as_i64().unwrap_or(0);
            let f = |v: &Value| v.as_f64().unwrap_or(0.0);
            Run {
                date: format!("{:04}-{:02}-{:02}", i(&sh["Year_0"]), i(&sh["Month_0"]), i(&sh["Day_0"])),
                success: sh["MissionSuccess_0"].as_bool().unwrap_or(false),
                stages: i(&sh["CompletedStages_0"]),
                secs: i(&sh["MissionTime_0"]),
                class: CLASSES.iter().find(|c| c.0.eq_ignore_ascii_case(class_id)).map_or("?", |c| c.1).to_string(),
                players: builds
                    .iter()
                    .map(|b| {
                        let id = b["PlayerCharacterID_0"].as_str().unwrap_or("");
                        let st = sh["BasicCharacterStats_0"].as_array().and_then(|a| a.iter().find(|s| s["PlayerId_0"] == b["PlayerId_0"])).cloned().unwrap_or_default();
                        Player {
                            name: s_of(&b["PlayerName_0"]),
                            class: CLASSES.iter().find(|c| c.0.eq_ignore_ascii_case(id)).map_or("?", |c| c.1).to_string(),
                            me: b["PlayerId_0"] == me,
                            level: i(&st["CharacterLevel_0"]),
                            kills: i(&st["TotalKills_0"]),
                            deaths: i(&st["TotalDeaths_0"]),
                            revived: i(&st["TotalRevived_0"]),
                            minerals: f(&st["TotalMineralsMined_0"]),
                            damage: f(&st["TotalCappedDamage_0"]),
                            healed: f(&st["TotalHealthRestored_0"]),
                            cause: crate::cosmetics::label(st["CauseOfDeath_0"].as_str().unwrap_or("")),
                        }
                    })
                    .collect(),
                difficulty: enum_label(&info["RunDifficulty_0"]),
                hazard: enum_label(&info["RunHazard_0"]),
                depth: enum_label(&info["RunDepth_0"]),
                kills: i(&stats["TotalKills_0"]),
                deaths: i(&stats["TotalDeaths_0"]),
                damage: f(&stats["TotalCappedDamage_0"]),
                cause: crate::cosmetics::label(stats["CauseOfDeath_0"].as_str().unwrap_or("")),
                cooper_kills: i(&sh["BasicCooperStats_0"]["TotalMachineGunKills_0"]) + i(&sh["BasicCooperStats_0"]["TotalRocketKills_0"]),
                cooper_damage: f(&sh["BasicCooperStats_0"]["TotalDamage_0"]),
                by_type: sorted(by_type),
                enemies: sorted(enemies),
            }
        })
        .collect();
    out.reverse();
    out.sort_by(|a, b| b.date.cmp(&a.date));
    out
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

/// Whether a GUID field holds `id`.
fn is_id(props: &mut Properties, name: &str, id: &str) -> bool {
    matches!(field(props, name), Some(Property::Struct(StructValue::Guid(g))) if g.to_string().eq_ignore_ascii_case(id))
}

/// Makes exactly the trophies in `want` (BiomeIndex, boss ID) claimed. Bosses already on the
/// wall keep their kill counts; missing ones are added by copying an existing entry, so the
/// save must already have at least one trophy.
fn set_trophies(p: &mut Properties, want: &[(i64, String)]) -> Result<(), String> {
    let no_wall = || t("Der Spielstand hat noch keine Trophäenwand – besiege einmal einen Boss.", "The save has no trophy wall yet – beat a boss once.").to_string();
    let Some(Property::Struct(StructValue::Struct(wall))) = field(p, "TrophyWallSave") else { return Err(no_wall()) };
    let Some(Property::Array(ValueVec::Struct(biomes))) = field(wall, "Biomes") else { return Err(no_wall()) };
    fn bosses_of(b: &mut StructValue) -> Option<&mut Vec<StructValue>> {
        match b {
            StructValue::Struct(b) => match field(b, "Bosses") {
                Some(Property::Array(ValueVec::Struct(v))) => Some(v),
                _ => None,
            },
            _ => None,
        }
    }
    fn idx_of(b: &mut StructValue) -> Option<i64> {
        match b {
            StructValue::Struct(b) => int_of(field(b, "BiomeIndex")),
            _ => None,
        }
    }
    let mut biome_tpl = biomes.first().cloned().ok_or_else(no_wall)?;
    let boss_tpl = biomes.iter_mut().find_map(|b| bosses_of(b).and_then(|v| v.first().cloned())).ok_or_else(no_wall)?;
    // Claim or unclaim what's there.
    for b in biomes.iter_mut() {
        let idx = idx_of(b).unwrap_or(-1);
        let Some(v) = bosses_of(b) else { continue };
        for boss in v.iter_mut() {
            let StructValue::Struct(boss) = boss else { continue };
            let on = want.iter().any(|(i, id)| *i == idx && is_id(boss, "BossID", id));
            let kills = int_of(field(boss, "KillCount")).unwrap_or(0);
            let claimed = int_of(field(boss, "ClaimedCount")).unwrap_or(0);
            if let Some(c) = field(boss, "ClaimedCount") {
                set_int(c, if on { claimed.max(1) } else { 0 });
            }
            if on {
                field(boss, "KillCount").map(|k| set_int(k, kills.max(1)));
            }
        }
    }
    // Add the trophies that aren't on the wall yet.
    for (idx, id) in want {
        let has = biomes.iter_mut().any(|b| {
            idx_of(b) == Some(*idx)
                && bosses_of(b).is_some_and(|v| v.iter_mut().any(|x| match x {
                    StructValue::Struct(x) => is_id(x, "BossID", id),
                    _ => false,
                }))
        });
        if has {
            continue;
        }
        let mut boss = boss_tpl.clone();
        if let StructValue::Struct(bp) = &mut boss {
            if let Some(Property::Struct(StructValue::Guid(g))) = field(bp, "BossID") {
                *g = uesave::FGuid::parse_str(id).map_err(|e| e.to_string())?;
            }
            for (name, value) in [("KillCount", 1), ("ClaimedCount", 1)] {
                field(bp, name).map(|x| set_int(x, value));
            }
            if let Some(Property::Bool(e)) = field(bp, "EliteKilled") {
                *e = false;
            }
        }
        let pos = biomes.iter_mut().position(|b| idx_of(b) == Some(*idx));
        let target = match pos {
            Some(i) => &mut biomes[i],
            None => {
                if let StructValue::Struct(bp) = &mut biome_tpl {
                    field(bp, "BiomeIndex").map(|x| set_int(x, *idx));
                }
                let mut nb = biome_tpl.clone();
                if let Some(v) = bosses_of(&mut nb) {
                    v.clear();
                }
                biomes.push(nb);
                biomes.last_mut().unwrap()
            }
        };
        if let Some(v) = bosses_of(target) {
            v.push(boss);
        }
    }
    Ok(())
}

/// Applies `plan` to the save, touching only the fields it names.
fn apply(save: &mut uesave::Save, plan: &Plan) -> Result<(), String> {
    let p = &mut save.root.properties;
    let no_chars = || t("Keine Charakterdaten im Spielstand.", "No character data in the save.").to_string();
    if plan.levels.iter().chain(&plan.ascensions).any(Option::is_some) {
        let Some(Property::Array(ValueVec::Struct(chars))) = field(p, "CharacterSaves") else { return Err(no_chars()) };
        for (i, (id, _)) in CLASSES.iter().enumerate() {
            let (level, asc_new) = (plan.levels.get(i).copied().flatten(), plan.ascensions.get(i).copied().flatten());
            if level.is_none() && asc_new.is_none() {
                continue;
            }
            for c in chars.iter_mut() {
                let StructValue::Struct(c) = c else { continue };
                let is_class = matches!(field(c, "SavegameID"), Some(Property::Struct(StructValue::Guid(g))) if g.to_string().eq_ignore_ascii_case(id));
                if !is_class {
                    continue;
                }
                if let Some(a) = asc_new {
                    field(c, "TimesAscended").map(|x| set_int(x, a.min(15) as i64)).ok_or_else(no_chars)?;
                }
                let asc = int_of(field(c, "TimesAscended")).unwrap_or(0) as u32;
                // A lower ascension can leave XP above the new highest level: clamp it too.
                let old = level_for_xp(int_of(field(c, "XP")).unwrap_or(0).max(0) as u64);
                let xp = xp_for_level(level.unwrap_or(old).clamp(1, max_level(asc))) as i64;
                if level.is_some() || old > max_level(asc) {
                    field(c, "XP").map(|x| set_int(x, xp)).ok_or_else(no_chars)?;
                }
            }
        }
    }
    for (id, amount, name) in [(MERIT_ID, plan.merits, t("Merits", "Merits")), (CHIPS_ID, plan.chips, t("Verbesserungs-Chips", "Enhancement chips"))] {
        let Some(m) = amount else { continue };
        let no_res = || crate::tf!("Keine {} im Spielstand gefunden.", "No {} found in the save.", name);
        let Some(Property::Struct(StructValue::Struct(res))) = field(p, "Resources") else { return Err(no_res()) };
        let Some(Property::Struct(StructValue::Struct(owned))) = field(res, "OwnedResources") else { return Err(no_res()) };
        let Some(Property::Array(ValueVec::Struct(list))) = field(owned, "OwnedResources") else { return Err(no_res()) };
        let entry = list.iter_mut().find_map(|r| match r {
            StructValue::Struct(r) => is_id(r, "SavegameID", id).then_some(r),
            _ => None,
        });
        match entry.and_then(|r| field(r, "Amount")) {
            Some(Property::Float(f)) => f.0 = m.min(9_999_999) as f32,
            _ => return Err(no_res()),
        }
    }
    if let Some(want) = &plan.trophies {
        set_trophies(p, want)?;
    }
    // All of them, or exactly the chosen ones; the tree's gates are opened either way.
    let nodes = if plan.all_enhancements { Some(ENHANCEMENT_NODES.to_vec()) } else { plan.enh_nodes.clone() };
    if let Some(mut nodes) = nodes {
        nodes.sort();
        nodes.dedup();
        let no_tree = || t("Der Spielstand hat noch keinen Verbesserungsbaum – öffne ihn einmal im Spiel.", "The save has no enhancement tree yet – open it once in the game.").to_string();
        let Some(Property::Struct(StructValue::Struct(tree))) = field(p, "EnhancementsTreeSave") else { return Err(no_tree()) };
        if !set_ints(field(tree, "NodesBought"), &nodes) || !set_ints(field(tree, "LocksUnlocked"), &ENHANCEMENT_LOCKS) {
            return Err(no_tree());
        }
    }
    if let Some(chosen) = &plan.cosmetics {
        let Some(Property::Raw(raw)) = field(p, "CosmeticTreeSaves") else {
            return Err(t("Der Spielstand hat noch keine Kosmetik-Daten – kaufe einmal etwas im Kosmetik-Menü.", "The save has no cosmetics data yet – buy something in the cosmetics menu once.").into());
        };
        let mut trees = parse_trees(raw).map_err(|e| crate::tf!("Kosmetik-Daten unbekannt ({}) – nichts geändert.", "Unknown cosmetics data ({}) – nothing changed.", e))?;
        for ((guid, _), nodes) in SHEETS.iter().zip(chosen) {
            let mut nodes = nodes.clone();
            nodes.sort();
            nodes.dedup();
            match trees.iter_mut().find(|tr| &tr.guid == guid) {
                Some(tr) => tr.nodes = nodes,
                None => trees.push(Tree { guid: *guid, nodes, locks: Vec::new() }),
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
        // Every link points at a node of the same sheet.
        for (_, sheet) in SHEETS {
            assert_eq!(sheet.len(), 90);
            assert!(sheet.iter().all(|n| n.3.iter().all(|l| sheet.iter().any(|m| m.0 == *l))));
        }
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
        assert!(before.merits.is_some());
        let r = runs(&src).unwrap();
        assert!(!r.is_empty() && r[0].class != "?" && r[0].difficulty.chars().all(|c| c != ':'), "{:?}", r.first());
        assert!(r.iter().any(|x| !x.by_type.is_empty()));
        // Team runs: everyone has their own numbers, and exactly one of them is the save's owner.
        let team = r.iter().find(|x| x.players.len() > 1).unwrap();
        assert_eq!(team.players.iter().filter(|p| p.me).count(), 1);
        assert!(team.players.iter().filter(|p| p.kills > 0).count() > 1, "{:?}", team.players);
        assert_eq!(team.players.iter().find(|p| p.me).unwrap().kills, team.kills);
        let plan = Plan {
            cosmetics: Some([sheet_ids(0), vec![12, 0]]),
            all_enhancements: true,
            enh_nodes: None,
            levels: vec![Some(15), None, None, None, Some(99)],
            ascensions: vec![None, None, Some(15), None, Some(3)],
            merits: Some(123456),
            chips: Some(500),
            trophies: Some((0..10).flat_map(|b| BOSSES.iter().map(move |x| (b, x.0.to_string()))).collect()),
        };
        assert!(before.chips.is_some() && before.trophies.as_ref().is_some_and(|t| !t.is_empty()));
        apply(&mut save, &plan).unwrap();
        let dir = std::env::temp_dir().join(format!("cmm-save-{}", crate::library::now()));
        fs::create_dir_all(&dir).unwrap();
        let out = dir.join("test_Player.sav");
        fs::write(&out, to_bytes(&save).unwrap()).unwrap();
        let s = load(&out).unwrap();
        assert_eq!(s.classes[1].xp, before.classes[1].xp, "classes without a new level keep their XP");
        assert_eq!(s.enhancements.len(), 92);
        // Every node of the enhancement table is one the save knows.
        let mut ids: Vec<i32> = crate::enhancements::TREE.iter().map(|n| n.0).collect();
        ids.sort();
        assert_eq!(ids, ENHANCEMENT_NODES);
        assert_eq!(s.cosmetics.as_ref().map(|c| (c[0].len(), c[1].clone())), Some((90, vec![0, 12])));
        assert_eq!(s.merits, Some(123456));
        assert_eq!(s.chips, Some(500));
        assert_eq!(s.trophies.as_ref().map(Vec::len), Some(40));
        // Taking trophies away again leaves only the chosen one.
        let only = vec![(3, BOSSES[1].0.to_string())];
        apply(&mut save, &Plan { trophies: Some(only.clone()), enh_nodes: Some(vec![3, 81]), ..Default::default() }).unwrap();
        fs::write(&out, to_bytes(&save).unwrap()).unwrap();
        let s = load(&out).unwrap();
        assert_eq!(s.trophies, Some(only));
        assert_eq!(s.enhancements, vec![3, 81]);
        assert_eq!(s.classes[2].ascensions, 15);
        assert_eq!(s.classes[4].ascensions, 3);
        assert_eq!(level_for_xp(s.classes[0].xp), 15);
        assert_eq!(level_for_xp(s.classes[4].xp), 18);
        let _ = fs::remove_dir_all(dir);
    }
}
