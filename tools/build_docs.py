#!/usr/bin/env python3
"""Writes docs/GAMES.md from the built game list. Run after build_catalog.py."""
import json, os
H = os.path.dirname(os.path.abspath(__file__))
idx = json.load(open(os.path.join(H, '..', 'src/data/games.idx.json'), encoding='utf-8'))
key = set(open(os.path.join(H, 'ci/needs_key.txt')).read().split())
o = ['# The %d games' % len(idx), '',
     'Most hosted first.', '',
     '- **Mods**: the Mods tab takes mods for this game.',
     '- **Account**: Steam only gives the server to an account that owns the game, so a window asks you to sign in.',
     '- **Tested**: "yes" means an automatic test installed it and it started on a clean Windows PC. "needs your key" means it installed, but needs a key, token or name from you before it starts. Blank means it has not been seen running yet.', '',
     'Minecraft was tested up to its licence question, for Vanilla, Paper, Fabric, Forge and NeoForge 26.4.1. Mods were seen loading in Rust, Valheim, V Rising, Counter-Strike 2 and 7 Days to Die.', '',
     'No test had a player join. %d games are "yes" today.' % sum(1 for x in idx if x.get('ok')), '',
     '| # | Game | Kind | Mods | Account | Tested |', '|---|---|---|---|---|---|']
for x in idx:
    o.append('| %d | %s | %s | %s | %s | %s |' % (x['rank'], x['name'].replace('|', '/'), x['cat'], 'yes' if x['mods'] else '', 'yes' if x.get('own') else '', 'yes' if x.get('ok') else 'needs your key' if x['id'] in key else ''))
o += ['', "The order of the top games follows the number of community servers online (gameserverkings.com, December 2026). Lower down it's a judgement call.", '']
open(os.path.join(H, '..', 'docs/GAMES.md'), 'w', encoding='utf-8').write('\n'.join(o))
