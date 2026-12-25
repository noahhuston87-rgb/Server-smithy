//! Built-in lists: console commands, game rules, server.properties settings.

use crate::json::Json;

/// (name, template, description). {placeholders} become fill-in fields.
/// Placeholder kinds by name: player, target -> online player picker; mode -> gamemode; others free text.
pub const COMMANDS: &[(&str, &str, &str, &str)] = &[
    ("Players", "Say to everyone", "say {message}", "Broadcast a message in chat"),
    ("Players", "Private message", "tell {player} {message}", "Whisper to one player"),
    ("Players", "List players", "list", "Show who is online"),
    ("Players", "Kick", "kick {player} {reason}", "Remove a player from the server"),
    ("Players", "Ban", "ban {player} {reason}", "Ban a player"),
    ("Players", "Unban", "pardon {player}", "Remove a ban"),
    ("Players", "Ban IP", "ban-ip {player}", "Ban a player's IP address"),
    ("Players", "Make operator", "op {player}", "Give admin rights"),
    ("Players", "Remove operator", "deop {player}", "Take away admin rights"),
    ("Players", "Whitelist add", "whitelist add {player}", "Allow a player when whitelist is on"),
    ("Players", "Whitelist remove", "whitelist remove {player}", ""),
    ("Players", "Whitelist on", "whitelist on", ""),
    ("Players", "Whitelist off", "whitelist off", ""),
    ("Players", "Game mode", "gamemode {mode} {player}", "survival / creative / adventure / spectator"),
    ("Players", "Teleport to player", "tp {player} {target}", "Move one player to another"),
    ("Players", "Teleport to coordinates", "tp {player} {x} {y} {z}", ""),
    ("Players", "Kill", "kill {player}", ""),
    ("Players", "Clear inventory", "clear {player}", ""),
    ("Items & effects", "Give item", "give {player} {item} {count}", "e.g. minecraft:diamond 64"),
    ("Items & effects", "Give effect", "effect give {player} {effect} {seconds} {level}", "1.13+; e.g. minecraft:speed"),
    ("Items & effects", "Clear effects", "effect clear {player}", "1.13+"),
    ("Items & effects", "Give XP levels", "experience add {player} {levels} levels", "1.13+ (1.12: xp {levels}L {player})"),
    ("Items & effects", "Enchant held item", "enchant {player} {enchantment} {level}", ""),
    ("World", "Set time day", "time set day", ""),
    ("World", "Set time night", "time set night", ""),
    ("World", "Clear weather", "weather clear", ""),
    ("World", "Rain", "weather rain", ""),
    ("World", "Thunder", "weather thunder", ""),
    ("World", "Difficulty", "difficulty {difficulty}", "peaceful / easy / normal / hard"),
    ("World", "Set world spawn", "setworldspawn {x} {y} {z}", ""),
    ("World", "Set player spawn", "spawnpoint {player} {x} {y} {z}", ""),
    ("World", "Game rule", "gamerule {rule} {value}", ""),
    ("World", "World border size", "worldborder set {size}", ""),
    ("World", "Kill dropped items", "kill @e[type=item]", "Clears lag from items on the ground"),
    ("World", "Seed", "seed", ""),
    ("Server", "Save world", "save-all", ""),
    ("Server", "Save off", "save-off", ""),
    ("Server", "Save on", "save-on", ""),
    ("Server", "Reload datapacks", "reload", ""),
    ("Server", "TPS (Forge)", "forge tps", "Ticks per second, Forge servers"),
    ("Server", "TPS (Paper)", "tps", "Paper/Spigot"),
    ("Server", "Stop server", "stop", ""),
];

pub fn commands_json(custom: &Json) -> Json {
    let mut v: Vec<Json> = COMMANDS
        .iter()
        .map(|(g, n, t, d)| Json::obj().with("group", *g).with("name", *n).with("template", *t).with("desc", *d).with("custom", false))
        .collect();
    if let Some(a) = custom.as_arr() {
        for c in a {
            v.push(c.clone().with("group", "My commands").with("custom", true));
        }
    }
    Json::Arr(v)
}

/// (rule, type, description, min minor version)
pub const GAMERULES: &[(&str, &str, &str, u32)] = &[
    ("keepInventory", "bool", "Keep items and XP after death", 4),
    ("doDaylightCycle", "bool", "Time of day advances", 6),
    ("doWeatherCycle", "bool", "Weather changes", 11),
    ("doMobSpawning", "bool", "Mobs spawn naturally", 4),
    ("mobGriefing", "bool", "Creepers/Endermen can change blocks", 4),
    ("doFireTick", "bool", "Fire spreads", 4),
    ("doMobLoot", "bool", "Mobs drop items", 4),
    ("doTileDrops", "bool", "Blocks drop items", 4),
    ("naturalRegeneration", "bool", "Health regenerates from food", 6),
    ("doInsomnia", "bool", "Phantoms spawn", 15),
    ("doImmediateRespawn", "bool", "Skip the death screen", 15),
    ("drowningDamage", "bool", "Drowning hurts", 15),
    ("fallDamage", "bool", "Falling hurts", 15),
    ("fireDamage", "bool", "Fire hurts", 15),
    ("freezeDamage", "bool", "Powder snow hurts", 17),
    ("doPatrolSpawning", "bool", "Pillager patrols", 15),
    ("doTraderSpawning", "bool", "Wandering traders", 15),
    ("announceAdvancements", "bool", "Announce advancements in chat", 12),
    ("showDeathMessages", "bool", "Show death messages", 8),
    ("commandBlockOutput", "bool", "Command blocks report to ops", 4),
    ("sendCommandFeedback", "bool", "Players see command results", 8),
    ("logAdminCommands", "bool", "Log admin commands", 8),
    ("reducedDebugInfo", "bool", "Hide coordinates in F3", 8),
    ("spectatorsGenerateChunks", "bool", "Spectators load new chunks", 12),
    ("disableElytraMovementCheck", "bool", "Disable elytra speed checks", 12),
    ("forgiveDeadPlayers", "bool", "Angry mobs forgive when you die", 16),
    ("universalAnger", "bool", "Angered neutral mobs attack everyone", 16),
    ("randomTickSpeed", "int", "Crop/plant growth speed (default 3)", 8),
    ("spawnRadius", "int", "Spawn area radius (default 10)", 9),
    ("maxEntityCramming", "int", "Entities in one block before damage", 11),
    ("playersSleepingPercentage", "int", "% of players who must sleep to skip night", 17),
    ("maxCommandChainLength", "int", "Command chain limit", 12),
];

/// Minecraft 1.21.11 and the 26 versions renamed every game rule: keepInventory became
/// keep_inventory, doDaylightCycle became advance_time. The old names are refused there.
/// (old name, new name)
const RENAMED: &[(&str, &str)] = &[
    ("keepInventory", "keep_inventory"),
    ("doDaylightCycle", "advance_time"),
    ("doWeatherCycle", "advance_weather"),
    ("doMobSpawning", "spawn_mobs"),
    ("mobGriefing", "mob_griefing"),
    ("doFireTick", "fire_spread_radius_around_player"),
    ("doMobLoot", "mob_drops"),
    ("doTileDrops", "block_drops"),
    ("doEntityDrops", "entity_drops"),
    ("naturalRegeneration", "natural_health_regeneration"),
    ("doInsomnia", "spawn_phantoms"),
    ("doImmediateRespawn", "immediate_respawn"),
    ("drowningDamage", "drowning_damage"),
    ("fallDamage", "fall_damage"),
    ("fireDamage", "fire_damage"),
    ("freezeDamage", "freeze_damage"),
    ("doPatrolSpawning", "spawn_patrols"),
    ("doTraderSpawning", "spawn_wandering_traders"),
    ("doWardenSpawning", "spawn_wardens"),
    ("announceAdvancements", "show_advancement_messages"),
    ("showDeathMessages", "show_death_messages"),
    ("commandBlockOutput", "command_block_output"),
    ("sendCommandFeedback", "send_command_feedback"),
    ("logAdminCommands", "log_admin_commands"),
    ("reducedDebugInfo", "reduced_debug_info"),
    ("spectatorsGenerateChunks", "spectators_generate_chunks"),
    ("disableElytraMovementCheck", "elytra_movement_check"),
    ("disableRaids", "raids"),
    ("forgiveDeadPlayers", "forgive_dead_players"),
    ("universalAnger", "universal_anger"),
    ("randomTickSpeed", "random_tick_speed"),
    ("spawnRadius", "respawn_radius"),
    ("maxEntityCramming", "max_entity_cramming"),
    ("playersSleepingPercentage", "players_sleeping_percentage"),
    ("maxCommandChainLength", "max_command_sequence_length"),
];

/// Does this Minecraft version use the new game rule names?
pub fn new_rule_names(mc: &str) -> bool {
    let patch: u32 = mc.split('.').nth(2).and_then(|p| p.split(|c: char| !c.is_ascii_digit()).next()).and_then(|p| p.parse().ok()).unwrap_or(0);
    let minor = crate::server::mc_minor(mc);
    minor >= 26 || (minor == 21 && patch >= 11)
}

/// A rule and its value the way this Minecraft version wants them. Names it doesn't
/// know (rules from mods) stay as they are.
pub fn rule_for(mc: &str, name: &str, value: &str) -> (String, String) {
    let same = (name.to_string(), value.to_string());
    if !new_rule_names(mc) {
        return same;
    }
    let Some((old, new)) = RENAMED.iter().find(|(o, _)| *o == name) else { return same };
    let v = match (*old, value) {
        // These two were turned around
        ("disableElytraMovementCheck" | "disableRaids", "true") => "false",
        ("disableElytraMovementCheck" | "disableRaids", "false") => "true",
        // On/off became a distance
        ("doFireTick", "true") => "128",
        ("doFireTick", "false") => "0",
        _ => value,
    };
    (new.to_string(), v.to_string())
}

pub fn gamerules_json(mc: &str) -> Json {
    let minor = crate::server::mc_minor(mc);
    let new = new_rule_names(mc);
    let mut list: Vec<Json> = GAMERULES
        .iter()
        .filter(|g| minor >= g.3)
        .map(|(n, t, d, _)| {
            let def = match *n {
                "randomTickSpeed" => "3",
                "spawnRadius" => "10",
                "maxEntityCramming" => "24",
                "playersSleepingPercentage" => "100",
                "maxCommandChainLength" => "65536",
                "keepInventory" | "doImmediateRespawn" | "reducedDebugInfo" | "disableElytraMovementCheck" | "universalAnger" => "false",
                _ => "true",
            };
            let (name, def) = rule_for(mc, n, def);
            let (t, d) = match *n {
                "doFireTick" if new => ("int", "How near a player fire spreads (128 normal, 0 = off)"),
                "disableElytraMovementCheck" if new => ("bool", "Check elytra speed"),
                _ => (*t, *d),
            };
            Json::obj().with("name", name).with("type", t).with("desc", d).with("default", def)
        })
        .collect();
    if minor >= 26 {
        for (n, d) in [("pvp", "Players can hurt each other"), ("spawn_monsters", "Monsters spawn"), ("raids", "Raids happen"), ("tnt_explodes", "TNT explodes"), ("command_blocks_work", "Command blocks work")] {
            list.push(Json::obj().with("name", n).with("type", "bool").with("desc", d).with("default", "true"));
        }
    }
    Json::Arr(list)
}

/// (key, group, type, label/description). type: bool | int | text | choice:a,b,c
pub const SETTINGS: &[(&str, &str, &str, &str)] = &[
    ("motd", "General", "text", "Message shown in the server list"),
    ("max-players", "General", "int", "Maximum players"),
    ("server-port", "General", "int", "Port (also set on the Launch tab)"),
    ("online-mode", "General", "bool", "Check accounts with Mojang (turn off only for offline/LAN play)"),
    ("white-list", "General", "bool", "Only whitelisted players can join"),
    ("enforce-whitelist", "General", "bool", "Kick players removed from the whitelist"),
    ("enable-status", "General", "bool", "Show in the server list"),
    ("hide-online-players", "General", "bool", "Hide the player list in the server browser"),
    ("gamemode", "Gameplay", "choice:survival,creative,adventure,spectator", "Default game mode"),
    ("force-gamemode", "Gameplay", "bool", "Put players in the default mode when they join"),
    ("difficulty", "Gameplay", "choice:peaceful,easy,normal,hard", "Difficulty"),
    ("hardcore", "Gameplay", "bool", "Hardcore (players are banned on death)"),
    ("pvp", "Gameplay", "bool", "Players can hurt each other"),
    ("allow-flight", "Gameplay", "bool", "Allow flying (needed for many mods; stops 'flying is not enabled' kicks)"),
    ("allow-nether", "Gameplay", "bool", "Nether is enabled"),
    ("spawn-monsters", "Gameplay", "bool", "Monsters spawn"),
    ("spawn-animals", "Gameplay", "bool", "Animals spawn"),
    ("spawn-npcs", "Gameplay", "bool", "Villagers spawn"),
    ("spawn-protection", "Gameplay", "int", "Blocks around spawn only ops can edit (0 = off)"),
    ("enable-command-block", "Gameplay", "bool", "Command blocks work"),
    ("player-idle-timeout", "Gameplay", "int", "Kick idle players after N minutes (0 = never)"),
    ("level-name", "World", "text", "World folder name"),
    ("level-seed", "World", "text", "Seed for new worlds"),
    ("level-type", "World", "text", "World type (minecraft:normal, minecraft:flat, ...)"),
    ("generate-structures", "World", "bool", "Villages, temples, etc."),
    ("max-world-size", "World", "int", "World border radius"),
    ("max-build-height", "World", "int", "Build height (old versions)"),
    ("view-distance", "Performance", "int", "View distance in chunks"),
    ("simulation-distance", "Performance", "int", "Simulation distance in chunks (1.18+)"),
    ("max-tick-time", "Performance", "int", "Watchdog: ms per tick before crash (-1 = off)"),
    ("network-compression-threshold", "Performance", "int", "Packet compression threshold"),
    ("entity-broadcast-range-percentage", "Performance", "int", "Entity visibility range %"),
    ("sync-chunk-writes", "Performance", "bool", "Safer but slower chunk saving"),
    ("server-ip", "Network", "text", "Bind address (leave empty)"),
    ("prevent-proxy-connections", "Network", "bool", "Block VPN/proxy connections"),
    ("rate-limit", "Network", "int", "Packets per second limit (0 = off)"),
    ("enable-query", "Network", "bool", "GameSpy query"),
    ("enable-rcon", "Network", "bool", "Remote console"),
    ("rcon.port", "Network", "int", "RCON port"),
    ("rcon.password", "Network", "text", "RCON password"),
    ("op-permission-level", "Permissions", "int", "Default op level (1-4)"),
    ("function-permission-level", "Permissions", "int", "Function permission level"),
    ("broadcast-console-to-ops", "Permissions", "bool", "Ops see console command output"),
    ("broadcast-rcon-to-ops", "Permissions", "bool", "Ops see RCON output"),
    ("resource-pack", "Resource pack", "text", "Resource pack URL"),
    ("resource-pack-sha1", "Resource pack", "text", "Resource pack SHA-1"),
    ("require-resource-pack", "Resource pack", "bool", "Kick players who decline it"),
];

/// What Minecraft uses when server.properties doesn't say.
pub fn setting_default(k: &str) -> &'static str {
    match k {
        "online-mode" | "enable-status" | "pvp" | "allow-nether" | "spawn-monsters" | "spawn-animals" | "spawn-npcs" | "generate-structures" | "sync-chunk-writes" | "broadcast-console-to-ops" | "broadcast-rcon-to-ops" => "true",
        "gamemode" => "survival",
        "difficulty" => "easy",
        "max-players" => "20",
        "server-port" => "25565",
        "spawn-protection" => "16",
        "view-distance" | "simulation-distance" => "10",
        "player-idle-timeout" | "rate-limit" => "0",
        "level-name" => "world",
        "max-world-size" => "29999984",
        "max-tick-time" => "60000",
        "network-compression-threshold" => "256",
        "entity-broadcast-range-percentage" => "100",
        "op-permission-level" => "4",
        "function-permission-level" => "2",
        "rcon.port" => "25575",
        "white-list" | "enforce-whitelist" | "hide-online-players" | "force-gamemode" | "hardcore" | "allow-flight" | "enable-command-block" | "prevent-proxy-connections" | "enable-query" | "enable-rcon" | "require-resource-pack" => "false",
        _ => "",
    }
}

/// server.properties difficulty can be a name (1.14+) or a number (older versions).
pub fn difficulty_name(v: &str) -> &'static str {
    match v.trim().to_lowercase().as_str() {
        "0" | "peaceful" => "peaceful",
        "1" | "easy" => "easy",
        "3" | "hard" => "hard",
        _ => "normal",
    }
}

pub fn difficulty_num(v: &str) -> u8 {
    match difficulty_name(v) {
        "peaceful" => 0,
        "easy" => 1,
        "hard" => 3,
        _ => 2,
    }
}

pub fn settings_json(entries: &[(String, String)]) -> Json {
    let mut v: Vec<Json> = Vec::new();
    for (k, g, t, d) in SETTINGS {
        let present = entries.iter().find(|(a, _)| a == k);
        v.push(
            Json::obj()
                .with("key", *k)
                .with("group", *g)
                .with("type", *t)
                .with("desc", *d)
                .with("value", present.map(|p| if *k == "difficulty" { difficulty_name(&p.1).to_string() } else { p.1.clone() }))
                .with("default", setting_default(k))
                .with("present", present.is_some()),
        );
    }
    for (k, val) in entries {
        if !SETTINGS.iter().any(|s| s.0 == k) {
            let t = if val == "true" || val == "false" { "bool" } else if val.parse::<i64>().is_ok() { "int" } else { "text" };
            v.push(Json::obj().with("key", k.as_str()).with("group", "Other").with("type", t).with("desc", "").with("value", val.as_str()).with("present", true));
        }
    }
    Json::Arr(v)
}

#[cfg(test)]
mod rule_tests {
    use super::*;
    #[test]
    fn renamed_rules() {
        let is = |a: &str, b: &str| (a.to_string(), b.to_string());
        assert!(new_rule_names("26.1") && new_rule_names("26.1.2") && new_rule_names("1.21.11"));
        assert!(!new_rule_names("1.21.1") && !new_rule_names("1.21.10") && !new_rule_names("1.20.1") && !new_rule_names(""));
        assert_eq!(rule_for("26.1", "keepInventory", "true"), is("keep_inventory", "true"));
        assert_eq!(rule_for("26.1", "keep_inventory", "true"), is("keep_inventory", "true"));
        assert_eq!(rule_for("26.1", "doFireTick", "false"), is("fire_spread_radius_around_player", "0"));
        assert_eq!(rule_for("26.1", "disableElytraMovementCheck", "true"), is("elytra_movement_check", "false"));
        assert_eq!(rule_for("26.1", "twilightforest:some_rule", "true"), is("twilightforest:some_rule", "true"));
        assert_eq!(rule_for("1.21.1", "keepInventory", "true"), is("keepInventory", "true"));
        // Every rule in the list has a new name, and none of the old ones is left
        let l = gamerules_json("26.1.2");
        assert!(l.as_arr().unwrap().iter().all(|r| !r.str_or("name", "").chars().any(|c| c.is_ascii_uppercase())));
        assert!(gamerules_json("1.21.1").as_arr().unwrap().iter().any(|r| r.str_or("name", "") == "keepInventory"));
    }
}
