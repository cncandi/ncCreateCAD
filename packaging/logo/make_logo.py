#!/usr/bin/env python3
"""The logo of ncCreateCAD with its own icon (icon.png): writes the SVGs
and the pictures made from them. Needs rsvg-convert, Inter and Pillow; then run
packaging/make_icons.py."""
import base64
import io
import subprocess
from pathlib import Path

from PIL import Image

HERE = Path(__file__).resolve().parent
ROOT = HERE.parent.parent
ASSETS = ROOT / "crates/app/assets"
NAVY, BLUE, WHITE = "#151D28", "#2DA9ED", "#FFFFFF"
ICON = base64.b64encode((HERE / "icon.png").read_bytes()).decode()


def tile(small=False):
    """The own icon of ncCreateCAD (the one of the DTR Zentrale) on a white tile."""
    return f'''<clipPath id="t"><rect width="256" height="256" rx="44"/></clipPath>
  <g clip-path="url(#t)"><rect width="256" height="256" fill="{WHITE}"/><image width="256" height="256" href="data:image/png;base64,{ICON}"/></g>'''


def word(x, y, size, ink=NAVY):
    return f'<text x="{x}" y="{y}" font-family="Inter Display" font-weight="800" font-size="{size}" letter-spacing="{-0.02 * size}" fill="{ink}">nc<tspan fill="{BLUE}">Create</tspan>CAD</text>'


def svg(w, h, body):
    return f'<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {w} {h}" width="{w}" height="{h}">\n  {body}\n</svg>\n'


def picture(text, width):
    png = subprocess.run(["rsvg-convert", "-w", str(width), "-f", "png"], input=text.encode(), capture_output=True, check=True).stdout
    return Image.open(io.BytesIO(png)).convert("RGBA")


def outlines(text):
    """The same with its letters as shapes, for computers without Inter."""
    return subprocess.run(["rsvg-convert", "-f", "svg"], input=text.encode(), capture_output=True, check=True).stdout.decode()


def lockup(w, h, side, size, gap, ink=NAVY, back="", x=0):
    y = (h - side) / 2
    return svg(w, h, f'{back}<g transform="translate({x} {y}) scale({side / 256})">{tile()}</g>{word(x + side + gap, h / 2 + 0.36 * size, size, ink)}')


def main():
    (HERE / "nccreatecad.svg").write_text(outlines(svg(256, 256, tile())))
    (HERE / "nccreatecad-small.svg").write_text(svg(256, 256, tile(True)))
    (HERE / "nccreatecad-banner.svg").write_text(outlines(lockup(1280, 224, 224, 158, 40)))
    picture(svg(256, 256, tile()), 1024).save(ASSETS / "app_logo.png", optimize=True)
    picture(svg(256, 256, tile(True)), 1024).save(ASSETS / "app_logo_small.png", optimize=True)
    # (Drawn at four times its place in the menu bar.)
    menu = svg(148, 22, f'<g transform="translate(0 0) scale({22 / 256})">{tile(True)}</g>{word(28, 16.6, 17)}')
    picture(menu, 592).save(ASSETS / "menu_banner.png", optimize=True)
    banner = lockup(1280, 224, 224, 158, 40)
    picture(banner, 1280).save(ASSETS / "home_banner.png", optimize=True)
    picture(banner, 1280).save(ROOT / "website/public/banner.png", optimize=True)
    picture(svg(640, 76, word(320, 58, 78, WHITE).replace("<text ", '<text text-anchor="middle" ')), 640).save(ROOT / "web/splash/name.webp", lossless=True)
    wide = lambda w, h, side, size, x: lockup(w, h, side, size, side * 0.18, back=f'<rect width="{w}" height="{h}" fill="#F0F2F5"/>', x=x)
    picture(wide(1400, 320, 200, 150, 120), 1400).convert("RGB").save(ROOT / "docs/images/banner.png", optimize=True)
    for name in ("og.jpg", "og-app.jpg"):
        picture(wide(1200, 630, 220, 128, 70), 1200).convert("RGB").save(ROOT / "website/public" / name, quality=90)


main()
