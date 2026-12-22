"""Recipes written for Server Smithy (games the AMP template set doesn't cover)."""
def f(k, l, t='text', d=None, h=None, **x):
    o = {'k': k, 'l': l, 't': t}
    if d is not None: o['d'] = d
    if h: o['h'] = h
    o.update(x); return o

def rust():
    g = {'id': 'rust', 'name': 'Rust', 'url': 'https://rust.facepunch.com/', 'root': './rust/', 'base': './rust/258550/', 'exe': '258550\\RustDedicated.exe', 'wd': '258550',
         'args': '-batchmode -nographics -logfile - +server.ip {{$ApplicationIPBinding}} +server.port {{$GamePort}} +server.queryport {{$QueryPort}} +rcon.ip 127.0.0.1 +rcon.port {{$RCONPort}} +rcon.password "{{$RemoteAdminPassword}}" +rcon.web 0 +app.port {{$AppPort}} +server.identity "smithy" {{$FormattedArgs}} {{CustomArgs}}',
         'fmt': '+{0} "{1}"', 'delim': ' ', 'exit': 'text', 'exits': 'quit', 'admin': 'SourceRCON', 'aref': 'RCONPort', 'pref': 'GamePort', 'max': '50',
         'ready': '^Server startup complete', 'join': r'^(?<endpoint>[\d.]+:\d+)/(?<userid>\d+)/(?<username>.+) joined \[.+\]$', 'leave': r'^(?<endpoint>[\d.]+:\d+)/(?<userid>\d+)/(?<username>.+) disconnecting: .+$',
         'ports': [{'r': 'GamePort', 'n': 'Game Port', 'x': 'udp', 'p': 28015}, {'r': 'QueryPort', 'n': 'Query Port', 'x': 'udp', 'p': 28017}, {'r': 'RCONPort', 'n': 'RCON Port (this PC only)', 'x': 'tcp', 'p': 28016}, {'r': 'AppPort', 'n': 'Rust+ App Port', 'x': 'tcp', 'p': 28082}],
         'stages': [{'n': 'Rust Dedicated Server', 'k': 'steamcmd', 'd': '258550', 'v': '{{ServerBranch}}'},
                    {'n': 'uMod / Oxide', 'k': 'fetchurl', 'd': 'https://umod.org/games/rust/download', 'a': 'oxide.zip', 't': '{{$FullBaseDir}}', 'z': 1, 'ow': 1, 'cs': 'ModFramework', 'cv': 'oxide'},
                    {'n': 'Carbon', 'k': 'fetchurl', 'd': 'https://github.com/CarbonCommunity/Carbon/releases/download/production_build/Carbon.Windows.Release.zip', 'a': 'carbon.zip', 't': '{{$FullBaseDir}}', 'z': 1, 'ow': 1, 'cs': 'ModFramework', 'cv': 'carbon'}],
         'pre': [], 'cfg': [], 'set': [
            f('server.hostname', 'Server Name', d='{{$ServerName}}', cl=1), f('server.description', 'Description', d='', cl=1, se=1), f('$MaxUsers', 'Player Limit', 'num', '50', p='server.maxplayers', cl=1, min='1', max='500', u='players'),
            f('server.level', 'Map Type', 'enum', 'Procedural Map', cl=1, e=[['Procedural Map', 'Procedural Map'], ['Barren', 'Barren'], ['HapisIsland', 'Hapis Island'], ['CraggyIsland', 'Craggy Island']], c='World'),
            f('server.worldsize', 'World Size', 'num', '3500', 'Bigger maps need much more memory. 3000-4500 suits most servers.', cl=1, min='1000', max='6000', u='metres', c='World'), f('server.seed', 'World Seed', 'num', '12345', 'Change this to get a different map. A new seed starts a new world.', cl=1, min='0', max='2147483647', c='World'),
            f('server.saveinterval', 'Save Interval', 'num', '300', cl=1, min='30', u='seconds', c='World'), f('server.levelurl', 'Custom Map URL', d='', cl=1, se=1, c='World'),
            f('server.gamemode', 'Game Mode', 'enum', 'vanilla', cl=1, e=[['vanilla', 'Vanilla'], ['softcore', 'Softcore'], ['survival', 'Survival'], ['hardcore', 'Hardcore'], ['primitive', 'Primitive']], c='Gameplay'),
            f('server.pve', 'PvE Mode', 'bool', 'false', 'Players who hurt other players take the damage themselves.', cl=1, e=[['True', 'true'], ['False', 'false']], c='Gameplay'),
            f('server.radiation', 'Radiation', 'bool', 'true', cl=1, e=[['True', 'true'], ['False', 'false']], c='Gameplay'), f('server.stability', 'Building Stability', 'bool', 'true', cl=1, e=[['True', 'true'], ['False', 'false']], c='Gameplay'),
            f('decay.scale', 'Building Decay Rate', 'num', '1', '0 turns decay off.', cl=1, min='0', max='10', c='Gameplay'), f('server.tags', 'Server Browser Tags', d='', h='Up to four, separated by commas: monthly, vanilla, pve, roleplay, creative ...', cl=1, se=1),
            f('server.url', 'Website', d='', cl=1, se=1), f('server.headerimage', 'Header Image URL', d='', cl=1, se=1), f('server.tickrate', 'Tick Rate', 'num', '30', cl=1, min='10', max='30', c='Performance'),
            f('ModFramework', 'Mod Framework', 'enum', 'none', 'Needed for plugins. Press Update after changing this. Servers with plugins are listed as Modded in the server browser. Rust updates remove it, so Server Smithy puts it back on each update.', e=[['none', 'None (vanilla)'], ['oxide', 'uMod / Oxide'], ['carbon', 'Carbon']], c='Mods'),
            f('ServerBranch', 'Steam Branch', 'enum', 'public', e=[['public', 'Public (default)'], ['staging', 'Staging']], c='Updates'), f('CustomArgs', 'Extra Start Options', d='', c='Advanced')]}
    return g, 252490, 'True'
OWN = {'rust': rust}

# Windows details the templates leave out.
_ts = lambda exe, folder: {'exe': '%s\\bin\\win_x64\\%s' % folder, 'wd': '%s/bin/win_x64' % folder[0], 'args': '-nosingle -homedir "{{$FullBaseDir}}." {{$FormattedArgs}}'}
_fs = lambda n: {'exe': 'game\\dedicatedServer.exe', 'wd': 'game', 'args': '', 'stages': [], 'cfg': [], 'set': [], 'tail': '',
    'byo': 'Farming Simulator %s servers need your own copy: install the GIANTS (non-Steam) Windows version into this server\'s "farming-simulator-%s\\game" folder, then press Start. The server is then controlled from the web page that dedicatedServer.exe shows.' % (n, n)}
OVERRIDE = {
    'euro-truck-simulator-2': _ts('', ('1948160', 'eurotrucks2_server.exe')),
    'american-truck-simulator': _ts('', ('2239530', 'amtrucks_server.exe')),
    'farming-simulator-25': _fs(25), 'farming-simulator-22': _fs(22), 'farming-simulator-19': _fs(19),
}
