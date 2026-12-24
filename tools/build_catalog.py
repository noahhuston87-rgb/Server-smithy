#!/usr/bin/env python3
"""Builds src/data/games.idx.json and src/data/games.dat.gz from the MIT-licensed
CubeCoders/AMPTemplates recipes plus our own mod table and hand-written recipes.

    git clone --depth 1 https://github.com/CubeCoders/AMPTemplates
    python3 tools/build_catalog.py path/to/AMPTemplates
"""
import base64, json, re, os, sys, gzip
from mods_table import MODS
from own_recipes import OWN, OVERRIDE
SRC = sys.argv[1]; HERE = os.path.dirname(os.path.abspath(__file__)); OUT = os.path.join(HERE, '..', 'src', 'data')

def text(f): return open(os.path.join(SRC, f), encoding='utf-8-sig').read()
def rj(f):
    if not f or not os.path.exists(os.path.join(SRC, f)): return []
    t = text(f)
    try: return json.loads(t)
    except ValueError: return json.loads(re.sub(r',\s*([\]}])', r'\1', t))
def inc(v):
    m = re.search(r'@IncludeJSON\[(.*)\]', v or '', re.I)
    if m: return rj(m.group(1))
    try: return json.loads(v) if v else []
    except ValueError: return []
def is_win(st): return st.get('UpdateSourcePlatform') in (None, '', 'All', 'Windows') and st.get('UpdateSourceArch') not in ('aarch64', 'arm64', 'Arm64', 'AArch64')

def unbrand(s, name):
    if not isinstance(s, str): return s
    s = re.sub(r'https?://(www\.)?cubecoders\.com/AMP[^\s<"\')]*', '', s)
    s = re.sub(r"\bAMP'?s\b", "Server Smithy's", s)
    return re.sub(r'\bAMP\b', 'Server Smithy', s)

def default(c):
    d = c.get('DefaultValue')
    if d is None: return None
    if isinstance(d, bool): d = 'true' if d else 'false'
    d = str(d)
    if re.search(r'AMP_Powered', d): return '{{$ServerNameSafe}}'
    if re.search(r'powered (by|with) AMP|AMP[- ]Powered|My Amp Host|AMP Host', d, re.I):
        nm = re.search('name|host', c['FieldName'] + c['DisplayName'], re.I)
        return '{{$ServerName}}' if nm or len(d) < 60 else ''
    d = re.sub(r'https?://(www\.)?cubecoders\.com/AMP[^\s<"\')]*', '', d)
    d = re.sub(r'(Powered[-_ ]?By[-_ ]?AMP|AMP(?=[a-z_]*(?:Server|World|Game|Save|Host)))', 'Smithy', d)
    return re.sub(r'\bAMP\b', 'Smithy', d)

# Asked Steam itself (tools/ci/steam_access.py): these only go to accounts that own the game.
NEEDS_ACCOUNT = set(open(os.path.join(HERE, 'ci', 'needs_account.txt')).read().split())

# Installed and started on a clean Windows PC by check-games.yml.
SEEN = set(open(os.path.join(HERE, 'ci', 'seen_running.txt')).read().split())

# Where a game's mods can be found and installed from inside the app.
HUB = {
    'valheim': {'site': 'thunderstore', 'key': 'valheim', 'need': {'bepinex_install': 'true'}},
    'v-rising': {'site': 'thunderstore', 'key': 'v-rising', 'need': {'BepInExEnabled': 'true'}},
    'nuclear-option': {'site': 'thunderstore', 'key': 'nuclear-option', 'need': {'InstallBepInEx': 'true'}},
    'titanfall2': {'site': 'thunderstore', 'key': 'northstar'},
    'rust': {'site': 'umod', 'key': 'rust', 'need': {'ModFramework': 'oxide'}},
    'satisfactory': {'site': 'ficsit', 'key': 'satisfactory'},
    'vintage-story-new': {'site': 'vintage', 'key': 'vintagestory'},
    'luanti': {'site': 'luanti', 'key': 'luanti'},
}
# Servers that ignore every polite way of closing.
HARD = set(open(os.path.join(HERE, 'ci', 'no_clean_stop.txt')).read().split())

# The few settings most people touch, in plain words. First match per line wins.
MAIN = [
    (r'(server |session )?(display )?name( of the server)?', 'Server name'),
    (r'(server|join|game|user|session|world)? ?password( to join)?', 'Password to join'),
    (r'(server )?admin(istrator)? password', 'Admin password'),
    (r'(player limit|max(imum)?( number of)? players?( count| limit)?|player slots|slots|max player count)', 'How many can play'),
    (r'(server )?admin(istrator)?s?( players| list| ids?| steam ?ids?)?', 'Admins'),
    (r'(server )?description', 'Description'),
    (r'(server )?(motd|message of the day)|welcome message', 'Welcome message'),
    (r'make server public|server is public|(list|show).* public.*|public(ly)? (server|visible|listed)|visible in (the )?server (list|browser)', 'Show in the public server list'),
    (r'(initial |server |starting |default )?map( name)?', 'Map'),
    (r'(world|save|world save|savegame) name', 'World name'),
    (r'(world|map) seed|seed', 'World seed'),
    (r'(world|map) size', 'World size'),
    (r'(initial |server )?game ?mode( preset)?', 'Game mode'),
    (r'(game )?difficulty( level)?|world preset', 'Difficulty'),
    (r'(enable |allow )?pvp( mode)?|(enable |allow )?friendly fire', None),
    (r'(enable )?(whitelist|allow ?list)', None),
    (r'(auto ?-?save|save) interval.*', 'Save every'),
    (r'(server )?region', 'Region'),
]
MAIN = [(re.compile('^(' + r + ')$', re.I), t) for r, t in MAIN]

def mark_main(g):
    used = set()
    for f in g['set']:
        if f.get('hid') or f['t'] == 'hidden': continue
        if f.get('req'): f['m'] = 0; continue
        for i, (rx, t) in enumerate(MAIN):
            if i not in used and rx.match(f['l'].strip()):
                used.add(i); f['m'] = i + 1
                if t and t.lower() != f['l'].lower(): f['pl'] = t
                break

_trucks = lambda n: [{'file': '%s/%s' % (n, f), 'from': '%s/%s' % (n, f), 'msg': 'This server needs two files from your own game. In %s, open the console (~), type "export_server_packages" and press Enter. Then start the server again: Server Smithy finds server_packages.sii and server_packages.dat in Documents\\%s and copies them. (The console is switched on with g_console "1" in that folder\'s config.cfg.)' % (n, n)} for f in ('server_packages.sii', 'server_packages.dat')]
NEED = {'euro-truck-simulator-2': _trucks('Euro Truck Simulator 2'), 'american-truck-simulator': _trucks('American Truck Simulator')}

def field(c, name):
    o = {'k': c['FieldName'], 'l': unbrand(c['DisplayName'], name).strip()}
    cat = (c.get('Subcategory') or c.get('Category') or 'Server').split(':')[0].strip()
    top = (c.get('Category') or '').split(':')[0].strip()
    if top == 'Valheim Plus': cat = 'Valheim Plus: ' + cat.lower()
    if cat != 'Server': o['c'] = cat
    h = unbrand((c.get('Description') or '').strip(), name)
    if h and h != o['l']: o['h'] = h
    t = (c.get('InputType') or 'text').lower()
    o['t'] = {'checkbox': 'bool', 'number': 'num', 'enum': 'enum', 'password': 'pass', 'textarea': 'area', 'list': 'list', 'hidden': 'hidden', 'url': 'text'}.get(t, 'text')
    d = default(c)
    if d not in (None, ''): o['d'] = d
    p = c.get('ParamFieldName')
    if p and p != o['k']: o['p'] = p
    if p == '' or p is None: o['np'] = 1
    if c.get('IncludeInCommandLine'): o['cl'] = 1
    if c.get('IsFlagArgument'): o['f'] = 1
    if c.get('SkipIfEmpty'): o['se'] = 1
    if c.get('Hidden') or t == 'hidden': o['hid'] = 1
    if c.get('ConfigTarget'): o['tgt'] = c['ConfigTarget']
    if c.get('Special'): o['sp'] = c['Special']
    if c.get('Required'): o['req'] = 1
    for a, b in (('MinValue', 'min'), ('MaxValue', 'max'), ('Suffix', 'u'), ('Placeholder', 'ph')):
        v = c.get(a)
        if v not in (None, '') and 'AMP' not in str(v): o[b] = str(v)
    e = c.get('EnumValues') or {}
    if e and o['t'] in ('enum', 'bool'):
        o['e'] = [[str(k), unbrand(str(v), name) if o['t'] == 'enum' else str(v)] for k, v in e.items()]
    return o

def stage(st, files):
    o = {'n': unbrand(st.get('UpdateStageName', ''), ''), 'k': st['UpdateSource'].lower()}
    d, a = st.get('UpdateSourceData'), st.get('UpdateSourceArgs')
    if o['k'] == 'fetchurl' and 'c7rs.com/AMPTemplates/' in str(d):
        f = d.split('/AMPTemplates/')[1]
        try: files[f] = unbrand(text(f), '') if not f.endswith('.ps1') else text(f)
        except UnicodeDecodeError: files[f] = 'base64:' + base64.b64encode(open(os.path.join(SRC, f), 'rb').read()).decode()
        o['k'] = 'bundled'; d = f; a = a or f
    if d not in (None, ''): o['d'] = str(d)
    if a not in (None, ''): o['a'] = str(a)
    for x, y in (('UpdateSourceTarget', 't'), ('UpdateSourceVersion', 'v'), ('UpdateSourceConditionSetting', 'cs'), ('UpdateSourceConditionValue', 'cv')):
        if st.get(x) not in (None, ''): o[y] = str(st[x])
    for x, y in (('UnzipUpdateSource', 'z'), ('OverwriteExistingFiles', 'ow'), ('DeleteAfterExtract', 'del'), ('SkipOnFailure', 'opt'), ('OneShot', 'once')):
        if st.get(x): o[y] = 1
    return o

def ports(ps, parent=None):
    out = []
    for p in ps or []:
        o = {'r': p['Ref'], 'n': p.get('Name') or p['Ref'], 'x': {'UDP': 'udp', 'TCP': 'tcp'}.get(p.get('Protocol'), 'both'), 'p': int(p['Port'])}
        if parent: o['of'] = parent; o['off'] = int(p.get('Offset') or 0)
        out.append(o); out += ports(p.get('ChildPorts'), p['Ref'])
    return out

def build(gid):
    kv = {}
    for l in open(os.path.join(SRC, gid + '.kvp'), encoding='utf-8-sig'):
        l = l.rstrip('\r\n')
        if '=' in l: k, v = l.split('=', 1); kv[k] = v
    name = kv['Meta.DisplayName']; files = {}
    g = {'id': gid, 'name': name, 'url': kv.get('Meta.URL', '')}
    for a, b in (('App.RootDir', 'root'), ('App.BaseDirectory', 'base'), ('App.ExecutableWin', 'exe'), ('App.WorkingDir', 'wd'), ('App.CommandLineArgs', 'args'),
                 ('App.WindowsCommandLineArgs', 'win'), ('App.CommandLineParameterFormat', 'fmt'), ('App.ExitString', 'exits'), ('App.AdminMethod', 'admin'),
                 ('App.AdminPortRef', 'aref'), ('App.PrimaryApplicationPortRef', 'pref'), ('Console.AppReadyRegex', 'ready'), ('Console.UserJoinRegex', 'join'),
                 ('Console.UserLeaveRegex', 'leave'), ('App.ApplicationReadyMode', 'rmode'), ('App.MaxUsers', 'max'), ('App.TailLogFilePath', 'tail'),
                 ('App.TelnetLoginFormat', 'tlogin')):
        v = kv.get(a, '')
        if v and v not in ('None', '^$', '$'): g[b] = v
    g['delim'] = kv.get('App.CommandLineParameterDelimiter', ' ')
    g['exit'] = 'text' if kv.get('App.ExitMethod') == 'String' else 'kill' if kv.get('App.ExitMethod') == 'Kill' else 'close'
    env = json.loads(kv.get('App.EnvironmentVariables') or '{}')
    env = {k: v for k, v in env.items() if not k.startswith(('LD_', 'WINE', 'DISPLAY'))}
    if env: g['env'] = env
    g['ports'] = ports(inc(kv.get('App.Ports')))
    g['stages'] = [stage(s, files) for s in inc(kv.get('App.UpdateSources')) if is_win(s)]
    g['pre'] = [stage(s, files) for s in inc(kv.get('App.PreStartStages')) if is_win(s)]
    g['set'] = [field(c, name) for c in rj(kv.get('Meta.ConfigManifest')) if not c['DisplayName'].strip().startswith('Please Note') and 'Hexium' not in c.get('Description', '')]
    cf = []
    for m in rj(kv.get('Meta.MetaConfigManifest')):
        if not m.get('ConfigFile') or 'LinuxServer' in m['ConfigFile']: continue
        o = {'file': m['ConfigFile'], 'type': m.get('ConfigType') or 'kvp', 'auto': 1 if m.get('AutoMap') else 0}
        for a, b in (('ConfigFormat', 'fmt'), ('ConfigFileTemplate', 'tpl'), ('Name', 'name'), ('ConfigEncoding', 'enc')):
            if m.get(a): o[b] = m[a]
        if m.get('Subsections'): o['sub'] = [[s.get('Heading', '$root'), s.get('SettingMappings', {})] for s in m['Subsections']]
        cf.append(o)
    g['cfg'] = cf
    if files: g['files'] = files
    img = re.match(r'steam:(\d+)', kv.get('Meta.DisplayImageSource', ''))
    anon = kv.get('App.SteamUpdateAnonymousLogin')
    return g, int(img.group(1)) if img else 0, anon

def main():
    rank = 0; idx = []; lines = []
    for l in open(os.path.join(HERE, 'games_top.txt')):
        l = l.strip()
        if not l or l.startswith('#'): continue
        gid, cat = [x.strip() for x in l.split('|')]; rank += 1
        if gid == 'minecraft':
            idx.append({'id': gid, 'name': 'Minecraft: Java Edition', 'cat': cat, 'rank': rank, 'img': 0, 'mods': 1, 'port': 25565, 'src': 'official', 'ok': 1}); continue
        g, img, anon = OWN[gid]() if gid in OWN else build(gid)
        g.update(OVERRIDE.get(gid, {}))
        g['stages'] = [x for x in g['stages'] if x['n'] != 'Create Readme File']
        for x in g['stages']:
            if x['n'] == 'Manage Mods': x['opt'] = 1   # its script stops when there are no mods
        if gid in HUB: g['hub'] = HUB[gid]
        g['need'] = NEED.get(gid, [])
        if not g['need']: del g['need']
        for f in g['set']:
            if gid == 'eco' and f['k'] == 'AuthUserToken':
                f['req'] = 1; f['h'] = 'Eco servers must be signed in to Strange Loop Games. Log in on https://play.eco/account, copy the server token and paste it here.'
        if gid == 'hurtworld':   # already on the command line; a second time in the file binds the port twice
            for f in g['set']:
                if f['k'] in ('$GamePort', '$QueryPort'): f['np'] = 1
        if gid == 'rimworld-together':
            g['exe2'] = ['GameServer.exe']; g['exe'] = 'RTServer.exe'
            for x in g['stages']:
                if x.get('d') == 'win-x64.zip': x['d'] = 'Server-win-x64.zip'
            for f in g['set']:
                if f['k'] == 'ReleaseVersion': f['h'] = 'Empty = the newest, which only works with RimWorld 1.7. If your players are on RimWorld 1.6, use 26.10.15.1. Everyone needs the matching mod version. Update the server after changing this.'; f['ph'] = '26.10.15.1'
        if gid in ('luanti', 'xonotic'): g['twin'] = 1   # only listen to Ctrl+C as console programs
        if gid == 'dysterra': g['notwin'] = 1   # never opens its ports as a console program
        if gid == 'fistful-of-frags': g['exe'] = g['exe'].replace('srcds.exe', 'srcds_win64.exe'); g['exe2'] = ['295230/srcds.exe']
        if gid in ('terraria', 'contagion', 'nuclear-dawn') or re.search(r'srcds(_[\w{}]+)?\.exe$', g['exe']): g['con'] = 1   # read the console itself
        if gid == 'insurgency': g['exe'] = g['exe'].replace('srcds.exe', 'srcds_x64.exe'); g['exe2'] = ['237410/srcds.exe']
        if gid == 'insurgency':
            g['args'] = g['args'].replace('+map {{map}}', '+map {{map}} {{MapMode}}')
            g['set'].insert(0, {'k': 'MapMode', 'l': 'Mode for the first map', 't': 'enum', 'd': 'push', 'np': 1, 'h': 'Which mode the first map starts in. Not every map has every mode. For maps ending in _coop use Checkpoint, Hunt or Outpost.',
                                'e': [[m, m.title()] for m in ('push', 'firefight', 'skirmish', 'occupy', 'ambush', 'strike', 'checkpoint', 'hunt', 'outpost')]})
        if gid == 'terraria': g['args'] += ' -noupnp'
        if gid == 'wreckfest': g['args'] = g['args'].replace('--save-dir={{$FullBaseDir}}saved', '--save-dir=saved')   # always taken from its own folder
        if gid == 'luanti':
            g['stages'].append({'n': 'Minetest Game', 'k': 'gitrepo', 'd': 'https://github.com/luanti-org/minetest_game', 't': '{{$FullBaseDir}}games/minetest_game'})
        for f in g['set']:
            if gid == 'luanti' and f['l'] == 'Game ID':
                f['d'] = 'minetest_game'; f['h'] = 'The game to run: the folder name in "games". Minetest Game comes with the server; more are on https://content.luanti.org.'
            # The official site gives the server to everyone; Steam only to owners.
            if gid == 'terraria' and f['k'] == 'DownloadSource': f['d'] = next(v for v, _ in f['e'] if v != 'steam')
        img = {'palworld': 1623730, 'enshrouded': 1203620, 'unturned': 304930, 'runescape-dragonwilds': 1374490, 'dragonwilds': 1374490}.get(gid, img)
        m = MODS.get(gid)
        if m: g['mods'] = m
        opts = sorted({s['cs'] for s in g['stages'] if s.get('cs')})
        rx = re.compile(r'mod|bepinex|oxide|carbon|ue4ss|plugin|cssharp|loader', re.I)
        g['modopts'] = [f['k'] for f in g['set'] if rx.search(f['k']) and (f['k'] in opts or f['k'] in (m or {}).get('opts', []))]
        steam = [s for s in g['stages'] if s['k'] == 'steamcmd' and s.get('d') != '1007']
        main_port = next((p['p'] for p in g['ports'] if p['r'] == g.get('pref')), g['ports'][0]['p'] if g['ports'] else 0)
        for f in g['set']:
            if f['k'] in ('bepinex_install', 'BepInExEnabled', 'InstallBepInEx'):
                f['l'] = 'Use mods (BepInEx)'; f['h'] = 'The mod loader that BepInEx plugins need.'
            if gid == 'rust' and f['k'] == 'ModFramework':
                f['l'] = 'Plugin loader'; f['h'] = 'Oxide has the most plugins on uMod. Carbon runs most of them too.'
        mark_main(g)
        e = {'id': gid, 'name': g['name'], 'cat': cat, 'rank': rank, 'img': img, 'port': main_port, 'src': 'steam' if steam else 'web', 'mods': 1 if (m or g['modopts']) else 0, 'set': sum(1 for f in g['set'] if not f.get('hid'))}
        if steam: e['app'] = int(re.sub(r'\D', '', steam[0]['d']) or 0)
        if gid in NEEDS_ACCOUNT: e['own'] = 1
        if gid in SEEN: e['ok'] = 1
        if gid in HARD: e['hard'] = 1
        idx.append(e); 
        body = json.dumps(g, ensure_ascii=False, separators=(',', ':')).replace('AMPServer', 'SmithyServer').replace('AMPStaxelServer', 'SmithyServer').replace(' the API, not AMP.', ' the API.').replace(', not AMP', '')
        body = re.sub(r'\ban AMP\b', 'a Smithy', body); body = re.sub(r'\bAMP\b', 'Server Smithy', body).replace('ConfigServerName=\\"AMP\\"', 'ConfigServerName=\\"{{$ServerName}}\\"')
        lines.append(gid + '\t' + body)
    os.makedirs(OUT, exist_ok=True)
    json.dump(idx, open(os.path.join(OUT, 'games.idx.json'), 'w', encoding='utf-8'), ensure_ascii=False, separators=(',', ':'))
    raw = '\n'.join(lines).encode()
    with open(os.path.join(OUT, 'games.dat.gz'), 'wb') as f:
        with gzip.GzipFile(filename='', mode='wb', fileobj=f, mtime=0, compresslevel=9) as z: z.write(raw)
    print(len(idx), 'games;', len(raw) // 1024, 'KB raw;', os.path.getsize(os.path.join(OUT, 'games.dat.gz')) // 1024, 'KB gz;', sum(e['mods'] for e in idx), 'with mods')
if __name__ == '__main__': main()
