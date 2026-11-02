"""Embed owned crafting assets. Generated HTML is never a second source of truth."""
from pathlib import Path
import re
import json

ROOT = Path(__file__).resolve().parents[1]


def build():
    target = ROOT / 'bdo-market-intelligence.html'
    html = target.read_text(encoding='utf-8')
    for name in ('crafting-engine.js', 'crafting-studio.js', 'vision-timers.js',
                 'crafting-loot-view.js', 'crafting-studio.css', 'recipe-browser.js'):
        marker = name.upper().replace('.', '_').replace('-', '_')
        start, end = f'/* OWNED {marker} START */', f'/* OWNED {marker} END */'
        assert html.count(start) == html.count(end) == 1, name
        source = (ROOT / 'desktop/assets' / name).read_text(encoding='utf-8-sig').strip()
        a, b = html.index(start), html.index(end)
        html = html[:a] + start + '\n' + source + '\n' + html[b:]
    recipes = json.dumps(json.loads((ROOT / 'desktop/assets/recipes.json').read_text(encoding='utf-8')), ensure_ascii=False, separators=(',', ':'))
    html, count = re.subn(r'    const RECIPES = .*?;\n', lambda _: '    const RECIPES = '+recipes+';\n', html, count=1)
    assert count == 1
    target.write_text(html, encoding='utf-8')
    print('Crafting assets and recipe data synchronized')


if __name__ == '__main__':
    build()
