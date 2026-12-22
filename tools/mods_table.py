"""How each game takes mods.
 dirs: [label, folder (from the server's base folder), extensions, mode]   mode: file | zip (each zip becomes its own folder) | merge (zip unpacked straight into the folder)
 ws:   Steam Workshop / mod-site support. kinds:
   ids   - ids go into a setting; the game downloads them itself
   one   - a single collection/map id goes into a setting
   folder- download, then copy each item to  <to>/<name>  (name: id or @id), optional keys copy + setting list
   zomboid, dst, conan, kf2 - game-specific
"""
SM = lambda g, extra=(): {'dirs': [['SourceMod plugins', g + '/addons/sourcemod/plugins', '.smx', 'file'], ['Addons', g + '/addons', '.vpk .vdf', 'merge'], ['Maps', g + '/maps', '.bsp .nav', 'file']] + list(extra),
      'note': 'Turn on Metamod + SourceMod under Mod loader and press Update first; plugins (.smx) need them.'}
GS = lambda g: {'dirs': [['AMX Mod X plugins', g + '/addons/amxmodx/plugins', '.amxx', 'file'], ['Maps', g + '/maps', '.bsp', 'file']], 'opts': ['InstallMetamod', 'InstallAMXModX'], 'note': 'Plugins need Metamod and AMX Mod X: turn both on under Mod loader and press Update.'}
def D(*dirs, note='', ws=None, opts=()):
    o = {'dirs': [list(d) for d in dirs]}
    if note: o['note'] = note
    if ws: o['ws'] = ws
    if opts: o['opts'] = list(opts)
    return o
def ids(app, key, sep=',', on=(), site='steam', **x): return dict({'kind': 'ids', 'app': app, 'set': key, 'sep': sep, 'on': list(on), 'site': site}, **x)
def one(app, key): return {'kind': 'one', 'app': app, 'set': key, 'site': 'steam'}
BEP = ['BepInEx plugins', 'BepInEx/plugins', '.dll', 'zip']
MODS = {
 'counter-strike2': D(['CounterStrikeSharp plugins', 'game/csgo/addons/counterstrikesharp/plugins', '.dll', 'zip'], ['Addons', 'game/csgo/addons', '.vdf', 'merge'], note='Plugins need Metamod and CounterStrikeSharp: turn both on under Mod loader and press Update.', ws=one(730, 'host_workshop_collection'), opts=['InstallMetamod', 'InstallCSSharp']),
 'dayz-original': D(note='Players need the same mods; the DayZ launcher sets them up when they join. DayZ mods need the Steam account you sign in with to own DayZ.', ws={'kind': 'folder', 'app': 221100, 'to': '', 'name': '@', 'keys': 'keys', 'set': 'mod', 'sep': ';', 'site': 'steam', 'login': 1}),
 'rust': D(['Oxide plugins', 'oxide/plugins', '.cs', 'file'], ['Carbon plugins', 'carbon/plugins', '.cs', 'file'], note='Choose uMod/Oxide or Carbon under Mod loader and press Update first. Plugins load while the server runs - no restart needed.', opts=['ModFramework']),
 'palworld': D(['Pak mods', 'Pal/Content/Paks/~mods', '.pak .ucas .utoc', 'merge'], ['LogicMods (blueprint)', 'Pal/Content/Paks/LogicMods', '.pak .ucas .utoc', 'merge'], ['UE4SS Lua mods', 'Pal/Binaries/Win64/ue4ss/Mods', '.lua', 'zip'], note='Lua and LogicMods need UE4SS unpacked into Pal/Binaries/Win64.', opts=['bGlobalEnableMod']),
 'ark-sa': D(note='Add mods by their CurseForge project ID. The server downloads them when it starts.', ws=ids(83374, 'modslist', ',', ['mods'], 'curseforge')),
 'ark-se': D(note='Add mods by Workshop link. ARK downloads them when it starts.', ws=ids(346110, 'GameModIds', ',', force={'automanagedmods': '-automanagedmods '})),
 'valheim': D(BEP, note='Turn on BepInEx under Mod loader and press Update first. Most Valheim mods must also be installed by every player.', opts=['bepinex_install']),
 'garrys-mod': D(['Addons (folders)', 'garrysmod/addons', '.gma', 'zip'], ['Maps', 'garrysmod/maps', '.bsp .nav', 'file'], note='Easiest way: put your addons in a Workshop collection and add the collection here.', ws=one(4000, 'host_workshop_collection')),
 'project-zomboid': D(['Local mods', 'Zomboid/mods', '', 'zip'], ws={'kind': 'zomboid', 'app': 108600, 'set': 'WorkshopItems', 'set2': 'Mods', 'sep': ';', 'site': 'steam'}),
 'seven-days-to-die': D(['Mods', 'Mods', '.dll', 'zip'], note='Each mod is a folder with a ModInfo.xml. Modded servers must have EasyAntiCheat turned off (EAC setting).'),
 'fivem': D(['Resources', 'server-data/resources', '', 'zip'], note='After adding a resource, add  ensure <resource name>  to server.cfg (Config files tab).'),
 'fivem-enhanced': D(['Resources', 'server-data/resources', '', 'zip'], note='After adding a resource, add  ensure <resource name>  to server.cfg (Config files tab).'),
 'redm': D(['Resources', 'server-data/resources', '', 'zip'], note='After adding a resource, add  ensure <resource name>  to server.cfg (Config files tab).'),
 'hytale': D(['Mods', 'Server/mods', '.jar .zip', 'file'], note='Drop in .jar or .zip mods. Players get server-side mods automatically when they join.'),
 'left-4-dead2': SM('left4dead2'), 'left-4-dead': SM('left4dead'), 'team-fortress2': SM('tf'), 'counter-strike-source': SM('cstrike'), 'half-life2dm': SM('hl2mp'), 'day-of-defeat-source': SM('dod'),
 'insurgency': SM('insurgency'), 'no-more-room-in-hell': SM('nmrih'), 'black-mesa': SM('bms'), 'fistful-of-frags': SM('fof'), 'pirates-vikings-knights2': SM('pvkii'), 'zombie-panic-source': SM('zps'), 'synergy': SM('synergy'),
 'alien-swarm-reactive-drop': D(['Addons', 'reactivedrop/addons', '.vpk', 'file']),
 'counter-strike16': GS('cstrike'), 'half-life': GS('valve'), 'counter-strike-czero': GS('czero'), 'team-fortress-classic': GS('tfc'), 'day-of-defeat': GS('dod'),
 'sven-co-op': D(['AngelScript plugins', 'svencoop_addon/scripts/plugins', '.as', 'file'], ['Maps', 'svencoop_addon/maps', '.bsp', 'file']),
 'satisfactory': D(['Mods', 'FactoryGame/Mods', '', 'zip'], note='Use the server (WindowsServer) download of each mod from ficsit.app, plus SML. Players need the same mods.'),
 'factorio': D(['Mods', 'mods', '.zip', 'file'], note='Drop in mod .zip files from mods.factorio.com as they are. Players are offered the same mods when they join.'),
 'arma3': D(['Missions', 'mpmissions', '.pbo', 'file'], ['Server keys', 'keys', '.bikey', 'file'], note='Players need the same mods. Workshop downloads need the Steam account you sign in with to own Arma 3.', ws={'kind': 'folder', 'app': 107410, 'to': '', 'name': '@', 'keys': 'keys', 'set': 'mod', 'sep': ';', 'site': 'steam', 'login': 1}),
 'arma2': D(['Missions', 'mpmissions', '.pbo', 'file'], ['Mod folders (@name)', '', '', 'zip'], note='List mod folders in the Load Mods setting.'),
 'v-rising': D(BEP, note='Turn on BepInEx under Mod loader and press Update first.', opts=['BepInExEnabled']),
 'squad-dedicated-server': D(ws={'kind': 'folder', 'app': 393380, 'to': 'SquadGame/Plugins/Mods', 'name': '', 'site': 'steam'}),
 'post-scriptum': D(ws={'kind': 'folder', 'app': 736220, 'to': 'PostScriptum/Plugins/Mods', 'name': '', 'site': 'steam'}),
 'conan-exiles-enhanced': D(['Pak mods', 'ConanSandbox/Mods', '.pak', 'file'], ws={'kind': 'conan', 'app': 440900, 'to': 'ConanSandbox/Mods', 'site': 'steam'}, note='Load order is the order of the list. Players are asked to get the same mods when they join.'),
 'unturned': D(['Rocket / OpenMod modules', 'Modules', '', 'zip'], ws=ids(304930, 'FileIDs', ',')),
 'minecraft-bedrock': D(['Behavior packs', 'behavior_packs', '.mcpack', 'zip'], ['Resource packs', 'resource_packs', '.mcpack', 'zip'], note='Packs also need to be listed in the world\'s world_behavior_packs.json / world_resource_packs.json.'),
 'killing-floor-2': D(['Mutators', 'KFGame/BrewedPC', '.u .kfm .upk', 'file'], ws={'kind': 'kf2', 'app': 232090, 'site': 'steam'}),
 'insurgencysandstorm': D(note='Uses mod.io: put the mod IDs in the Mods setting and turn on Mods Enabled.'),
 'dont-starve-together': D(['Local mods', 'mods', '', 'zip'], ws={'kind': 'dst', 'app': 322330, 'site': 'steam'}),
 'the-forest': D(), 'arma-reforger': D(note='Put the mod list in the Load Mods setting (ID and name from reforger.armaplatform.com/workshop). The server downloads them.'),
 'beammp': D(['Client mods (cars, maps)', 'Resources/Client', '.zip', 'file'], ['Server plugins (Lua)', 'Resources/Server', '.lua', 'zip'], note='Client mods are sent to players when they join.'),
 'assetto-corsa': D(['Cars', 'content/cars', '', 'zip'], ['Tracks', 'content/tracks', '', 'zip']), 'assetto-corsa-comp': D(),
 'theisle-evrima': D(), 'soulmask': D(note='Add mods by Workshop link. The server downloads them when it starts.', ws=ids(2646460, 'mod', ',')),
 'icarus': D(['Pak mods', 'Icarus/Content/Paks/mods', '.pak', 'file'], note='Players need the same mods.'),
 'abiotic-factor': D(['Pak mods', 'AbioticFactor/Content/Paks/LogicMods', '.pak .ucas .utoc', 'merge']),
 'sa-mp': D(['Gamemodes', 'gamemodes', '.amx', 'file'], ['Filterscripts', 'filterscripts', '.amx', 'file'], ['Plugins', 'plugins', '.dll', 'file']),
 'open-mp': D(['Gamemodes', 'gamemodes', '.amx', 'file'], ['Filterscripts', 'filterscripts', '.amx', 'file'], ['Components', 'components', '.dll', 'file'], ['Plugins', 'plugins', '.dll', 'file']),
 'mta-sa': D(['Resources', 'mods/deathmatch/resources', '.zip', 'file'], note='Resources stay zipped. Start them with  start <name>  in the console or in mtaserver.conf.'),
 'ragemp': D(['Server packages', 'packages', '', 'zip'], ['Client packages', 'client_packages', '', 'zip']),
 'vintage-story-new': D(['Mods', 'data/Mods', '.zip .cs .dll', 'file'], note='Drop in mod .zip files from mods.vintagestory.at as they are.'),
 'tmodloader14': D(['Mods', 'ModLoader/Mods', '.tmod', 'file'], note='The folder also needs enabled.json listing the mods; Server Smithy keeps it up to date for you.'),
 'tshock': D(['TShock plugins', 'ServerPlugins', '.dll', 'file']),
 'scp-secret-laboratory': D(),
 'farming-simulator-25': D(['Mods', 'mods', '.zip', 'file']), 'farming-simulator-22': D(['Mods', 'mods', '.zip', 'file']), 'farming-simulator-19': D(['Mods', 'mods', '.zip', 'file']),
 'barotrauma': D(['Local mods', 'LocalMods', '', 'zip'], note='Also add the mod under contentpackages in config_player.xml.'),
 'stardew-valley': D(['SMAPI mods', 'Mods', '', 'zip'], note='Players need SMAPI and usually the same mods.'),
 'starbound': D(['Mods', 'mods', '.pak', 'zip'], ws={'kind': 'folder', 'app': 211820, 'to': 'mods', 'name': '', 'site': 'steam', 'login': 1}),
 'eco': D(['Mods', 'Mods', '.dll .cs', 'merge'], note='Most Eco mods are zips with a Mods folder inside; Server Smithy unpacks them into place.'),
 'stationeers': D(BEP, opts=['InstallBepInEx'], note='Turn on BepInEx under Mod loader and press Update first.'), 'nuclear-option': D(BEP, opts=['InstallBepInEx'], note='Turn on BepInEx under Mod loader and press Update first.'),
 'avorion': D(['Mods', 'mods', '', 'zip'], note='Also list the mod in the galaxy\'s modconfig.lua.'),
 'openttd': D(['NewGRFs', 'newgrf', '.grf .tar', 'file'], ['AIs', 'ai', '.tar', 'file'], ['Game scripts', 'game', '.tar', 'file']),
 'rising-storm2-vietnam': D(), 'killing-floor': D(['Mutators', 'System', '.u .ucl .int', 'file'], ['Maps', 'Maps', '.rom', 'file']),
 'tes3mp': D(['Lua scripts', 'server/scripts/custom', '.lua', 'zip'], note='Add  require("custom.<name>")  to server/scripts/customScripts.lua.'),
 'skyrim-together-reborn': D(), 'mount-and-blade2': D(['Modules', 'Modules', '', 'zip'], note='Add the module name to the start options.'), 'mount-and-blade-warband': D(['Modules', 'Modules', '', 'zip']),
 'necesse': D(['Mods', 'mods', '.jar', 'file']), 'myth-of-empires': D(ws=ids(1371580, 'SteamModList', ',')),
 'miscreated': D(ws=None, note='Set steam_ugc in hosting.cfg to the Workshop ID.'), 'hurtworld': D(ws=ids(393420, 'loadmod', ',')),
 'reign-of-kings': D(['Oxide plugins', 'Saves/oxide/plugins', '.cs', 'file'], opts=['InstalluMod']),
 'rising-world': D(['Plugins', 'Plugins', '.jar', 'zip']), 'colony-survival': D(['Mods', 'gamedata/mods', '', 'zip']),
 'space-engineers-generic': D(note='Add mods to the world with the Mods settings, by Workshop ID. The server downloads them.'), 'space-engineers-torch': D(['Torch plugins', 'Plugins', '.zip', 'file']),
 'sapiens': D(['Mods', 'mods', '', 'zip']), 'wreckfest': D(['Mods', 'mods', '', 'zip'], note='List the mod folder names in the Enabled Mods setting.'),
 'mxbikes': D(['Tracks & bikes', 'mods', '.pkz', 'merge']), 'kissmp': D(['Mods', 'mods', '.zip', 'file'], note='Sent to players when they join.'),
 'kerbal-space-program': D(['Server plugins', 'Plugins', '.dll', 'file']),
 'ground-branch': D(note='Put mod.io IDs in the Mods List setting.'), 'operation-harsh-doorstop': D(ws={'kind': 'folder', 'app': 736590, 'to': 'HarshDoorstop/Mods', 'name': '', 'site': 'steam'}),
 'natural-selection-2': D(note='Add Workshop IDs (hex) with the mods start option.'), 'contagion': D(['Maps', 'contagion/maps', '.bsp', 'file']),
 'titanfall2': D(['Northstar mods', 'R2Northstar/mods', '', 'zip']), 'chivalry-medieval-warfare': D(ws=ids(219640, 'sdkfileid', ',')),
 'puck': D(['Plugins', 'Plugins', '.dll', 'zip']), 'broke-protocol': D(['Plugins', 'Plugins', '.dll', 'file'], ['Assets', 'AssetBundles', '.bpa', 'file']),
 'luanti': D(['Mods', 'mods', '', 'zip'], ['Games', 'games', '', 'zip'], note='Turn mods on in the world\'s world.mt:  load_mod_<name> = true'),
 'staxel': D(['Mods', 'mods', '', 'zip']), 'starmade': D(['Mods', 'mods', '.jar', 'file']), 'wurm-unlimited': D(['Server mods', 'mods', '', 'merge'], opts=['ModLauncher']),
 'mindustry': D(['Mods', 'config/mods', '.zip .jar', 'file'], ['Maps', 'config/maps', '.msav', 'file']), 'openrct2': D(['Plugins', 'user-data/plugin', '.js', 'file']),
 'rimworld-together': D(['Required mods', 'Mods/Required', '', 'zip'], ['Optional mods', 'Mods/Optional', '', 'zip']), 'supertuxkart': D(),
 'ut2004': D(['System files', 'System', '.u .ucl .int', 'file'], ['Maps', 'Maps', '.ut2', 'file']), 'ut99': D(['System files', 'System', '.u .int', 'file'], ['Maps', 'Maps', '.unr', 'file']),
 'quake3-arena': D(['Paks & maps', 'baseq3', '.pk3', 'file']), 'xonotic': D(['Paks & maps', 'ServerData/data', '.pk3', 'file']), 'wolfenstein-et': D(['Paks & maps', 'etmain', '.pk3', 'file']),
 'teeworlds': D(['Maps', 'data/maps', '.map', 'file']), 'mordhau': D(note='Uses mod.io: put mod IDs in Game.ini (Config files tab).'), 'renegadex': D(),
 'path-of-titans': D(note='Put mod IDs in the Mods setting.'), 'tower-unite': D(), 'staxel': D(['Mods', 'mods', '', 'zip']), 'portal-knights': D(),
}
MODS = {k: v for k, v in MODS.items() if v['dirs'] or v.get('ws') or v.get('note')}
