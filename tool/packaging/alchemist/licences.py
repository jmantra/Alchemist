#!/usr/bin/env python3
"""Writes the licence texts of every Rust library inside Alchemist, for its zip:
  licences.py <target triple> <output file>
Reads them from the crates' own sources (cargo metadata), so it needs no network after a build."""
import json, os, re, subprocess, sys

triple, out = sys.argv[1:3]
meta = json.loads(subprocess.run(
    ['cargo', 'metadata', '--format-version', '1', '--locked', '--filter-platform', triple],
    check=True, stdout=subprocess.PIPE).stdout)
packages = {p['id']: p for p in meta['packages']}
nodes = {n['id']: n for n in meta['resolve']['nodes']}
todo = [i for i, p in packages.items() if p['name'] == 'alchemist-plugin']
seen = set()
while todo:
    i = todo.pop()
    if i not in seen:
        seen.add(i)
        todo += [d['pkg'] for d in nodes[i]['deps'] if any(k['kind'] is None for k in d['dep_kinds'])]

texts, without = {}, []  # (licence text -> the crates that carry it)
for p in sorted((packages[i] for i in seen if packages[i]['source']), key=lambda p: (p['name'], p['version'])):
    name = f"{p['name']} {p['version']} ({p['license'] or 'see its text'}) {p['repository'] or ''}".strip()
    folder = os.path.dirname(p['manifest_path'])
    files = [f for f in sorted(os.listdir(folder))
             if re.match(r'(?i)(licen[cs]e|copying|notice|copyright|unlicense)', f) and os.path.isfile(os.path.join(folder, f))]
    if p['name'] == 'epaint_default_fonts':  # (each font's own, beside it)
        files = [f'fonts/{f}' for f in sorted(os.listdir(os.path.join(folder, 'fonts'))) if f.endswith('.txt')]
    if not files:
        without.append(f"{name}, by {', '.join(p['authors']) or 'its contributors'}")
    for f in files:
        text = open(os.path.join(folder, f), encoding='utf-8', errors='replace').read().replace('\r\n', '\n').strip()
        texts.setdefault(text, []).append(name)

with open(out, 'w', encoding='utf-8', newline='\n') as o:
    o.write('Rust libraries inside Alchemist, with their licence texts\n\n')
    if without:
        o.write('These name their licence but carry no text of their own; the standard texts are below:\n')
        o.writelines(f'  {n}\n' for n in without)
    for text, names in texts.items():
        o.write('\n' + '=' * 80 + '\n' + '\n'.join(dict.fromkeys(names)) + '\n' + '-' * 80 + '\n' + text + '\n')
print(f'{len(seen)} crates, {len(texts)} texts, {len(without)} without')
