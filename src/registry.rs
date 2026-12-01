//! Lists of items, blocks, effects, enchantments and mobs for command dropdowns.
//! Built from the game files on this PC (client jar from a launcher, the server jar,
//! and every mod jar), then cached per server.

use crate::json::Json;
use crate::server::Server;
use crate::util;
use crate::zip::ZipReader;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

const EFFECTS: &[&str] = &["speed", "slowness", "haste", "mining_fatigue", "strength", "instant_health", "instant_damage", "jump_boost", "nausea", "regeneration", "resistance", "fire_resistance", "water_breathing", "invisibility", "blindness", "night_vision", "hunger", "weakness", "poison", "wither", "health_boost", "absorption", "saturation", "glowing", "levitation", "luck", "unluck", "slow_falling", "conduit_power", "dolphins_grace", "bad_omen", "hero_of_the_village", "darkness", "trial_omen", "raid_omen", "wind_charged", "weaving", "oozing", "infested"];
const ENCHANTS: &[&str] = &["protection", "fire_protection", "feather_falling", "blast_protection", "projectile_protection", "respiration", "aqua_affinity", "thorns", "depth_strider", "frost_walker", "binding_curse", "soul_speed", "swift_sneak", "sharpness", "smite", "bane_of_arthropods", "knockback", "fire_aspect", "looting", "sweeping", "sweeping_edge", "efficiency", "silk_touch", "unbreaking", "fortune", "power", "punch", "flame", "infinity", "luck_of_the_sea", "lure", "loyalty", "impaling", "riptide", "channeling", "multishot", "quick_charge", "piercing", "density", "breach", "wind_burst", "mending", "vanishing_curse"];

#[derive(Default)]
struct Acc {
    items: BTreeMap<String, String>,
    blocks: BTreeMap<String, String>,
    effects: BTreeMap<String, String>,
    enchantments: BTreeMap<String, String>,
    entities: BTreeMap<String, String>,
    names: BTreeMap<String, String>, // lang key -> name
}

fn pretty(id: &str) -> String {
    let p = id.rsplit(':').next().unwrap_or(id);
    let p = p.rsplit('/').next().unwrap_or(p);
    p.split('_').filter(|w| !w.is_empty()).map(|w| {
        let mut c = w.chars();
        match c.next() {
            Some(f) => f.to_uppercase().collect::<String>() + c.as_str(),
            None => String::new(),
        }
    }).collect::<Vec<_>>().join(" ")
}

fn stem(path: &str) -> Option<&str> {
    let f = path.rsplit('/').next()?;
    f.strip_suffix(".json")
}

/// Look through one jar's file list (and its English names).
fn scan_jar(z: &mut ZipReader, acc: &mut Acc) {
    let names: Vec<String> = z.entries.iter().map(|e| e.name.clone()).collect();
    for n in &names {
        let parts: Vec<&str> = n.split('/').collect();
        if parts.len() < 4 {
            continue;
        }
        let ns = parts[1];
        let Some(id) = stem(n) else { continue };
        if id.is_empty() || id.starts_with('_') {
            continue;
        }
        let full = format!("{}:{}", ns, id);
        match (parts[0], parts[2]) {
            ("assets", "models") if parts.len() == 5 && parts[3] == "item" => {
                acc.items.entry(full).or_default();
            }
            ("assets", "items") if parts.len() == 4 => {
                acc.items.entry(full).or_default();
            }
            ("assets", "blockstates") if parts.len() == 4 => {
                acc.blocks.entry(full).or_default();
            }
            ("data", "loot_tables") | ("data", "loot_table") if parts.len() == 5 => match parts[3] {
                "blocks" => {
                    acc.blocks.entry(full.clone()).or_default();
                    acc.items.entry(full).or_default();
                }
                "entities" => {
                    acc.entities.entry(full).or_default();
                }
                _ => {}
            },
            ("data", "recipes") | ("data", "recipe") if parts.len() == 4 && ns == "minecraft" => {
                acc.items.entry(full).or_default();
            }
            ("data", "enchantment") if parts.len() == 4 => {
                acc.enchantments.entry(full).or_default();
            }
            ("data", "mob_effect") if parts.len() == 4 => {
                acc.effects.entry(full).or_default();
            }
            _ => {}
        }
    }
    for n in &names {
        let l = n.to_lowercase();
        if l.starts_with("assets/") && l.ends_with("/lang/en_us.json") {
            if let Some(d) = z.read_name(n) {
                if let Ok(Json::Obj(v)) = Json::parse(&String::from_utf8_lossy(&d)) {
                    for (k, x) in v {
                        if let Some(s) = x.as_str() {
                            let (cat, rest) = match k.split_once('.') {
                                Some(a) => a,
                                None => continue,
                            };
                            // item.ns.id / block.ns.id / effect.ns.id / enchantment.ns.id / entity.ns.id
                            let mut it = rest.splitn(2, '.');
                            let (Some(ns), Some(id)) = (it.next(), it.next()) else { continue };
                            if id.contains('.') {
                                continue; // descriptions, variants, etc.
                            }
                            let full = format!("{}:{}", ns, id);
                            match cat {
                                "effect" => {
                                    acc.effects.insert(full.clone(), s.to_string());
                                }
                                "enchantment" => {
                                    acc.enchantments.insert(full.clone(), s.to_string());
                                }
                                "entity" => {
                                    acc.entities.insert(full.clone(), s.to_string());
                                }
                                _ => {}
                            }
                            acc.names.insert(format!("{}.{}", cat, full), s.to_string());
                        }
                    }
                }
            }
        }
    }
}

fn open_nested(z: &mut ZipReader, inner: &str, tmp: &Path) -> Option<ZipReader> {
    let d = z.read_name(inner)?;
    std::fs::write(tmp, d).ok()?;
    ZipReader::open(tmp).ok()
}

/// The vanilla client jar for this version, from any launcher installed here.
fn client_jar(mc: &str) -> Option<PathBuf> {
    let appdata = std::env::var("APPDATA").unwrap_or_default();
    let home = std::env::var("USERPROFILE").or_else(|_| std::env::var("HOME")).unwrap_or_default();
    let c = [
        format!("{}/.minecraft/versions/{v}/{v}.jar", appdata, v = mc),
        format!("{}/curseforge/minecraft/Install/versions/{v}/{v}.jar", home, v = mc),
        format!("{}/PrismLauncher/libraries/com/mojang/minecraft/{v}/minecraft-{v}-client.jar", appdata, v = mc),
        format!("{}/ModrinthApp/meta/versions/{v}/{v}.jar", appdata, v = mc),
        format!("{}/com.modrinth.theseus/meta/versions/{v}/{v}.jar", appdata, v = mc),
        format!("{}/.minecraft/versions/{v}/{v}.jar", home, v = mc),
    ];
    c.into_iter().map(PathBuf::from).find(|p| p.is_file())
}

fn signature(server: &Server) -> String {
    let dir = server.dir();
    let mut sig = server.mc_version();
    for sub in ["mods", "plugins"] {
        if let Ok(rd) = std::fs::read_dir(dir.join(sub)) {
            let mut n = 0u64;
            let mut t = 0i64;
            for e in rd.flatten() {
                n += 1;
                t = t.wrapping_add(util::mtime_secs(&e.path()));
            }
            sig.push_str(&format!("|{}:{}:{}", sub, n, t));
        }
    }
    sig.push_str(&format!("|client:{}", client_jar(&server.mc_version()).is_some()));
    sig
}

pub fn build(server: &Server) -> Json {
    let dir = server.dir();
    let tmp = std::env::temp_dir().join(format!("smithy-reg-{}.jar", std::process::id()));
    let mut acc = Acc::default();
    let mut sources: Vec<String> = vec![];
    let mc = server.mc_version();
    if let Some(cj) = client_jar(&mc) {
        if let Ok(mut z) = ZipReader::open(&cj) {
            scan_jar(&mut z, &mut acc);
            sources.push(format!("Minecraft {} game files", mc));
        }
    }
    // Server jars (vanilla data), including the nested jar in 1.18+ servers and Forge's.
    let mut jars: Vec<PathBuf> = vec![];
    if let Ok(rd) = std::fs::read_dir(&dir) {
        for e in rd.flatten() {
            if e.file_name().to_string_lossy().to_lowercase().ends_with(".jar") {
                jars.push(e.path());
            }
        }
    }
    let mut libs = vec![];
    util::walk_files(&dir.join("libraries").join("net").join("minecraft").join("server"), &mut libs);
    jars.extend(libs.into_iter().filter(|p| p.extension().map(|x| x == "jar").unwrap_or(false)));
    let mut vers = vec![];
    util::walk_files(&dir.join("versions"), &mut vers);
    jars.extend(vers.into_iter().filter(|p| p.extension().map(|x| x == "jar").unwrap_or(false)));
    for j in jars {
        if let Ok(mut z) = ZipReader::open(&j) {
            let nested: Vec<String> = z.entries.iter().filter(|e| e.name.starts_with("META-INF/versions/") && e.name.ends_with(".jar")).map(|e| e.name.clone()).collect();
            scan_jar(&mut z, &mut acc);
            for n in nested {
                if let Some(mut inner) = open_nested(&mut z, &n, &tmp) {
                    scan_jar(&mut inner, &mut acc);
                }
            }
        }
    }
    // Mods
    let mut nmods = 0;
    if let Ok(rd) = std::fs::read_dir(dir.join("mods")) {
        for e in rd.flatten() {
            let n = e.file_name().to_string_lossy().to_lowercase();
            if n.ends_with(".jar") {
                if let Ok(mut z) = ZipReader::open(&e.path()) {
                    scan_jar(&mut z, &mut acc);
                    nmods += 1;
                }
            }
        }
    }
    let _ = std::fs::remove_file(&tmp);
    if nmods > 0 {
        sources.push(format!("{} mods", nmods));
    }
    for e in EFFECTS {
        acc.effects.entry(format!("minecraft:{}", e)).or_default();
    }
    for e in ENCHANTS {
        acc.enchantments.entry(format!("minecraft:{}", e)).or_default();
    }
    // Old (1.12) versions use the "item.x.name" style; drop obviously broken ids.
    let names = acc.names.clone();
    let named = |m: BTreeMap<String, String>, keys: &[&str]| -> Json {
        Json::Arr(
            m.into_iter()
                .filter(|(id, _)| id.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || "_:/.-".contains(c)))
                .map(|(id, n)| {
                    let name = if !n.is_empty() {
                        n
                    } else {
                        keys.iter().find_map(|k| names.get(&format!("{}.{}", k, id)).cloned()).unwrap_or_else(|| pretty(&id))
                    };
                    Json::Arr(vec![Json::Str(id), Json::Str(name)])
                })
                .collect(),
        )
    };
    let mut items = acc.items;
    for b in acc.blocks.keys() {
        // most blocks are also items
        if !b.ends_with("_wall_torch") && !b.contains("potted_") && !b.ends_with("_stem") && !b.contains("wall_") {
            items.entry(b.clone()).or_default();
        }
    }
    Json::obj()
        .with("items", named(items, &["item", "block"]))
        .with("blocks", named(acc.blocks, &["block"]))
        .with("effects", named(acc.effects, &["effect"]))
        .with("enchantments", named(acc.enchantments, &["enchantment"]))
        .with("entities", named(acc.entities, &["entity"]))
        .with("sources", Json::Arr(sources.into_iter().map(Json::from).collect()))
        .with("has_client", client_jar(&mc).is_some())
}

static BUILDING: Mutex<Vec<String>> = Mutex::new(Vec::new());

/// Cached list, or {building:true} while it's made in the background.
pub fn get(server: &Arc<Server>, force: bool) -> Json {
    let cache = server.root.join(".smithy-registry.json");
    let sig = signature(server);
    if !force {
        if let Some(j) = util::read_string(&cache).and_then(|t| Json::parse(&t).ok()) {
            if j.str_or("sig", "") == sig {
                return j;
            }
        }
    }
    {
        let mut b = BUILDING.lock().unwrap();
        if b.contains(&server.id) {
            return Json::obj().with("building", true);
        }
        b.push(server.id.clone());
    }
    let s = server.clone();
    std::thread::spawn(move || {
        let j = build(&s).with("sig", sig);
        let _ = util::write_atomic(&cache, j.to_string().as_bytes());
        BUILDING.lock().unwrap().retain(|x| x != &s.id);
    });
    Json::obj().with("building", true)
}
