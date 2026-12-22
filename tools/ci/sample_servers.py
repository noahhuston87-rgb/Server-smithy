"""Makes a few made-up servers so the screens have something to show."""
import json,os,shutil,gzip,time
import sys
H=sys.argv[1]
R={}
for l in gzip.open('src/data/games.dat.gz','rt',encoding='utf-8'):
    i,b=l.split('\t',1); R[i]=json.loads(b)
def mk(name,game,ports=None,**k):
    d=f'{H}/servers/{name}'; os.makedirs(d+'/server',exist_ok=True)
    p={'name':name,'game':game,'max_ram_mb':6144,'min_ram_mb':2048,'installed_at':int(time.time())-90000,**k}
    if ports: p['ports']=ports
    json.dump(p,open(d+'/smithy-rs.json','w'))
    if game!='minecraft':
        e=R[game]; f=os.path.join(d,'server',e['root'].replace('\\','/'),e['exe'].replace('\\','/')); os.makedirs(os.path.dirname(f),exist_ok=True); open(f,'w').write('x')
    return d+'/server'
m=mk('Berk','minecraft',mc_version='1.20.1',loader='forge')
open(m+'/server.properties','w').write('server-port=25565\nmotd=Berk\ndifficulty=hard\nmax-players=20\nspawn-monsters=true\n')
open(m+'/server.jar','w').write('x'); os.makedirs(m+'/mods'); os.makedirs(m+'/config')
for x in ['IsleOfBerk-1.2.0.jar','jei-1.20.1.jar','create-0.5.1.jar.disabled']: open(m+'/mods/'+x,'w').write('x'*50000)
open(m+'/config/isleofberk.toml','w').write('[spawns]\n\t# How often night furies spawn\n\tnightfury_weight = 4\n\t#Dragons grief blocks\n\tgrief = true\n\tname = "Berk"\n')
open(m+'/usercache.json','w').write('[{"name":"Toothless","uuid":"0b1c2d3e-0000-0000-0000-000000000001"},{"name":"Hiccup","uuid":"0b1c2d3e-0000-0000-0000-000000000002"}]')
open(m+'/ops.json','w').write('[{"name":"Hiccup","uuid":"0b1c2d3e-0000-0000-0000-000000000002","level":4}]')
v=mk('Vikings','valheim',{'ApplicationPort1':2456})
mk('Rust Weekend','rust'); mk('Zomboid Crew','project-zomboid')if 'project-zomboid' in R else None
b=f'{H}/servers/Berk/backups'; os.makedirs(b); open(b+'/Berk 2026-12-21 auto.zip','w').write('x'*90000); open(b+'/Berk 2026-12-20.zip','w').write('x'*90000)

