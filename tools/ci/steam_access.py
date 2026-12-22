"""Which game servers does Steam give to anyone, and which need an account that owns the game?
Starts each download anonymously and stops it as soon as Steam answers."""
import gzip, json, os, subprocess, sys, time, shutil, threading, urllib.request, zipfile, io

part, parts = int(sys.argv[1]), int(sys.argv[2])
if not os.path.exists('sc/steamcmd.exe'):
    zipfile.ZipFile(io.BytesIO(urllib.request.urlopen('https://steamcdn-a.akamaihd.net/client/installer/steamcmd.zip').read())).extractall('sc')
    subprocess.run(['sc/steamcmd.exe', '+quit'])
apps = []
for l in gzip.open('src/data/games.dat.gz', 'rt', encoding='utf-8'):
    gid, body = l.split('\t', 1)
    for st in json.loads(body)['stages']:
        if st['k'] == 'steamcmd':
            apps.append((gid, st['d']))
            break
for gid, app in apps[part::parts]:
    d = os.path.abspath('dl')
    p = subprocess.Popen(['sc/steamcmd.exe', '+force_install_dir', d, '+login', 'anonymous', '+app_update', app, '+quit'], stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True, errors='replace')
    threading.Timer(100, p.kill).start()
    res = 'TIMEOUT'
    for line in p.stdout:
        if 'downloading' in line or 'preallocating' in line or 'committing' in line or 'Success!' in line:
            res = 'ANON'; break
        if 'ERROR' in line or 'No subscription' in line or 'Invalid platform' in line:
            res = 'NO ' + line.strip()[:120]; break
    p.kill(); p.wait()
    shutil.rmtree(d, ignore_errors=True)
    print('ACCESS', gid, app, res, flush=True)
