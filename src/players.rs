//! Players: everyone who has joined, op/whitelist/ban state, live actions, .dat editing.

use crate::json::Json;
use crate::nbt::{self, Tag};
use crate::server::{is_player_name, Server};
use crate::util;
use std::path::PathBuf;
use std::sync::Arc;

fn read_list(server: &Server, file: &str) -> Vec<Json> {
    util::read_string(&server.dir().join(file))
        .and_then(|t| Json::parse(&t).ok())
        .and_then(|j| j.as_arr().cloned())
        .unwrap_or_default()
}

fn names_in(list: &[Json]) -> Vec<String> {
    list.iter().map(|e| e.str_or("name", "").to_lowercase()).collect()
}

pub fn player_dat(server: &Server, uuid: &str) -> PathBuf {
    server.world_dir().join("playerdata").join(format!("{}.dat", uuid))
}

pub fn list(server: &Server) -> Json {
    let usercache = read_list(server, "usercache.json");
    let ops = read_list(server, "ops.json");
    let wl = read_list(server, "whitelist.json");
    let bans = read_list(server, "banned-players.json");
    let online = server.online();
    let st = server.store.lock().unwrap().clone();
    let mut people: Vec<(String, String)> = Vec::new(); // (name, uuid)
    let mut add = |name: &str, uuid: &str| {
        if name.is_empty() {
            return;
        }
        if let Some(e) = people.iter_mut().find(|(n, _)| n.eq_ignore_ascii_case(name)) {
            if e.1.is_empty() {
                e.1 = uuid.to_string();
            }
        } else {
            people.push((name.to_string(), uuid.to_string()));
        }
    };
    for l in [&usercache, &ops, &wl, &bans] {
        for e in l.iter() {
            add(&e.str_or("name", ""), &e.str_or("uuid", ""));
        }
    }
    if let Some(Json::Obj(u)) = st.get("uuids") {
        for (n, id) in u {
            add(n, id.as_str().unwrap_or(""));
        }
    }
    for n in &online {
        add(n, "");
    }
    let opn = names_in(&ops);
    let wln = names_in(&wl);
    let bnn = names_in(&bans);
    let wl_on = server.props().get("white-list").map(|v| v == "true").unwrap_or(false);
    let mut out = Vec::new();
    for (name, uuid) in people {
        let lname = name.to_lowercase();
        let op_level = ops.iter().find(|o| o.str_or("name", "").to_lowercase() == lname).map(|o| o.i64_or("level", 4)).unwrap_or(0);
        let mut p = Json::obj()
            .with("name", name.clone())
            .with("uuid", uuid.clone())
            .with("online", online.iter().any(|o| o.eq_ignore_ascii_case(&name)))
            .with("op", opn.contains(&lname))
            .with("op_level", op_level)
            .with("whitelisted", wln.contains(&lname))
            .with("banned", bnn.contains(&lname))
            .with("has_data", !uuid.is_empty() && player_dat(server, &uuid).exists());
        if let Some(t) = st.get("last_seen").and_then(|l| l.get(&name)) {
            p.set("last_seen", t.clone());
        }
        if let Some(d) = st.get("deaths").and_then(|l| l.get(&name)) {
            p.set("last_death", d.clone());
        }
        if let Some(Json::Obj(h)) = st.get("homes").and_then(|l| l.get(&name)) {
            p.set("homes", Json::Obj(h.clone()));
        }
        out.push(p);
    }
    out.sort_by(|a, b| {
        b.bool_or("online", false)
            .cmp(&a.bool_or("online", false))
            .then(a.str_or("name", "").to_lowercase().cmp(&b.str_or("name", "").to_lowercase()))
    });
    Json::obj().with("players", Json::Arr(out)).with("whitelist_on", wl_on)
}

/// Live actions through console commands. Returns the commands sent.
pub fn action(server: &Arc<Server>, name: &str, act: &str, args: &Json) -> Result<Vec<String>, String> {
    if !is_player_name(name) {
        return Err("bad player name".into());
    }
    let modern = server.modern();
    let effect = |e: &str, secs: i64, amp: i64| {
        let e = if e.contains(':') { e.to_string() } else { format!("minecraft:{}", e) };
        if modern {
            format!("effect give {} {} {} {}", name, e, secs, amp)
        } else {
            format!("effect {} {} {} {}", name, e, secs, amp)
        }
    };
    let a = |k: &str| args.str_or(k, "");
    let cmds: Vec<String> = match act {
        "op" => vec![format!("op {}", name)],
        "deop" => vec![format!("deop {}", name)],
        "whitelist" => vec![format!("whitelist add {}", name)],
        "unwhitelist" => vec![format!("whitelist remove {}", name)],
        "kick" => vec![format!("kick {} {}", name, a("reason")).trim().to_string()],
        "ban" => vec![format!("ban {} {}", name, a("reason")).trim().to_string()],
        "pardon" => vec![format!("pardon {}", name)],
        "heal" => vec![effect("instant_health", 1, 10), effect("regeneration", 5, 4)],
        "feed" => vec![effect("saturation", 1, 20)],
        "kill" => vec![format!("kill {}", name)],
        "clear" => vec![format!("clear {}", name)],
        "gamemode" => {
            let m = a("mode");
            if modern {
                vec![format!("gamemode {} {}", m, name)]
            } else {
                let n = match m.as_str() { "survival" => "0", "creative" => "1", "adventure" => "2", _ => "3" };
                vec![format!("gamemode {} {}", n, name)]
            }
        }
        "give" => vec![format!("give {} {} {}", name, a("item"), args.i64_or("count", 1))],
        "effect" => vec![effect(&a("effect"), args.i64_or("seconds", 30), args.i64_or("level", 1).max(1) - 1)],
        "xp" => {
            if modern {
                vec![format!("experience add {} {} levels", name, args.i64_or("levels", 1))]
            } else {
                vec![format!("xp {}L {}", args.i64_or("levels", 1), name)]
            }
        }
        "tp_to_player" => vec![format!("tp {} {}", name, a("target"))],
        "tp_here" => vec![format!("tp {} {}", a("target"), name)],
        "tp_coords" => {
            let l = crate::server::Loc {
                x: args.get("x").and_then(|v| v.as_f64()).ok_or("x?")?,
                y: args.get("y").and_then(|v| v.as_f64()).ok_or("y?")?,
                z: args.get("z").and_then(|v| v.as_f64()).ok_or("z?")?,
                dim: args.str_or("dim", "minecraft:overworld"),
            };
            if let Some(c) = server.get_pos(name) {
                let mut st = server.store.lock().unwrap();
                if st.get("back").is_none() {
                    st.set("back", Json::obj());
                }
                st.get_mut("back").unwrap().set(name, c.to_json());
            }
            server.save_store();
            server.teleport(name, &l);
            return Ok(vec![format!("tp {} {} {} {}", name, l.x, l.y, l.z)]);
        }
        "tp_death" => {
            let d = server.store.lock().unwrap().get("deaths").and_then(|d| d.get(name)).cloned().ok_or("No death recorded for this player")?;
            let l = crate::server::Loc::from_json(&d).ok_or("The death position wasn't recorded")?;
            server.teleport(name, &l);
            return Ok(vec![format!("tp {} to death point {}", name, l.short())]);
        }
        "tp_spawn" => {
            let l = server.spawn_loc();
            server.teleport(name, &l);
            return Ok(vec![format!("tp {} to spawn", name)]);
        }
        "position" => {
            let l = server.get_pos(name).ok_or("Couldn't read position (is the player online?)")?;
            return Ok(vec![format!("{} ({})", l.short(), l.dim)]);
        }
        _ => return Err(format!("unknown action {}", act)),
    };
    // whitelist/op/ban work offline too by editing files? Keep it simple: need running server.
    if !server.is_running() {
        return Err("Start the server to do this (or edit the character while it's stopped).".into());
    }
    for c in &cmds {
        server.send(c);
    }
    Ok(cmds)
}

// ---------------------------------------------------------------- .dat editing
pub fn read_dat(server: &Server, uuid: &str) -> Result<Json, String> {
    let p = player_dat(server, uuid);
    let (_, t, _) = nbt::read_file(&p)?;
    let num = |k: &str| t.get(k).and_then(|v| v.as_f64());
    let ab = t.get("abilities");
    let abn = |k: &str| ab.and_then(|a| a.get(k)).and_then(|v| v.as_f64()).map(|v| v != 0.0);
    let pos = match t.get("Pos") {
        Some(Tag::List(_, v)) => Json::Arr(v.iter().map(|x| Json::from(x.as_f64())).collect()),
        _ => Json::Null,
    };
    let dim = match t.get("Dimension") {
        Some(Tag::String(s)) => Json::from(s.as_str()),
        Some(x) => Json::from(x.as_f64()),
        None => Json::Null,
    };
    let quick = Json::obj()
        .with("Health", num("Health"))
        .with("foodLevel", num("foodLevel"))
        .with("foodSaturationLevel", num("foodSaturationLevel"))
        .with("XpLevel", num("XpLevel"))
        .with("playerGameType", num("playerGameType"))
        .with("mayfly", abn("mayfly"))
        .with("flying", abn("flying"))
        .with("invulnerable", abn("invulnerable"))
        .with("instabuild", abn("instabuild"))
        .with("Pos", pos)
        .with("Dimension", dim);
    let bak = p.with_extension("dat_smithy.bak");
    Ok(Json::obj()
        .with("quick", quick)
        .with("tree", nbt::to_json(&t))
        .with("has_backup", bak.exists())
        .with("modified", util::mtime_secs(&p)))
}

/// edits: [{path:["abilities","mayfly"], value:"1"}, ...]
pub fn write_dat(server: &Server, name: &str, uuid: &str, edits: &Json) -> Result<usize, String> {
    if server.online().iter().any(|o| o.eq_ignore_ascii_case(name)) {
        return Err(format!("{} is online. The game would overwrite these changes — kick them first or use the live actions.", name));
    }
    let p = player_dat(server, uuid);
    let (rn, mut t, gz) = nbt::read_file(&p)?;
    let mut n = 0;
    for e in edits.as_arr().ok_or("edits must be a list")? {
        let path: Vec<String> = e
            .get("path")
            .and_then(|x| x.as_arr())
            .ok_or("edit needs a path")?
            .iter()
            .map(|s| s.as_str().map(|x| x.to_string()).unwrap_or_else(|| s.as_i64().unwrap_or(0).to_string()))
            .collect();
        let v = match e.get("value") {
            Some(Json::Str(s)) => s.clone(),
            Some(Json::Bool(b)) => if *b { "1".into() } else { "0".into() },
            Some(Json::Num(x)) => x.to_string(),
            _ => return Err("edit needs a value".into()),
        };
        // abilities shortcuts may not exist in old files: create byte flags
        if path.len() == 2 && path[0] == "abilities" && t.path_mut(&path).is_none() {
            if let Some(Tag::Compound(v2)) = t.get_mut("abilities") {
                v2.push((path[1].clone(), Tag::Byte(0)));
            }
        }
        nbt::set_scalar(&mut t, &path, &v).map_err(|er| format!("{}: {}", path.join("/"), er))?;
        n += 1;
    }
    let bak = p.with_extension("dat_smithy.bak");
    std::fs::copy(&p, &bak).map_err(|e| format!("couldn't back up the file: {}", e))?;
    nbt::write_file(&p, &rn, &t, gz)?;
    Ok(n)
}

pub fn restore_dat(server: &Server, uuid: &str) -> Result<(), String> {
    let p = player_dat(server, uuid);
    let bak = p.with_extension("dat_smithy.bak");
    if !bak.exists() {
        return Err("No backup of this character yet".into());
    }
    std::fs::copy(&bak, &p).map(|_| ()).map_err(|e| e.to_string())
}
