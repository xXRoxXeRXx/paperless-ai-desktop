"""Writes the tray icon variants into src-tauri/icons/tray/ from the app icon.

idle.png is the app icon; synchronizing, paused and problem add a badge in the corner, in the
light-theme status colours of src/app.css (info, warn, danger) with a white glyph, so the states
also differ without colour. Run `python scripts/generate-tray-icons.py` after the app icon changes.
"""

from pathlib import Path

from PIL import Image, ImageDraw

ROOT = Path(__file__).resolve().parent.parent
ICONS = ROOT / "src-tauri" / "icons"
OUT = ICONS / "tray"
SIZE = 32
WORK = 256  # drawn large, then scaled down for smooth edges

INFO = (0x21, 0x60, 0xD6, 255)
WARN = (0xC7, 0x7A, 0x00, 255)  # --warn is a text colour; a brighter amber reads better as a dot
DANGER = (0xD0, 0x2C, 0x3C, 255)
WHITE = (255, 255, 255, 255)


def base() -> Image.Image:
    return Image.open(ICONS / "128x128@2x.png").convert("RGBA").resize((WORK, WORK), Image.LANCZOS)


def badge(colour, glyph) -> Image.Image:
    image = base()
    draw = ImageDraw.Draw(image)
    # Badge in the lower right corner with a white ring that separates it from the icon.
    radius = WORK * 0.25
    cx, cy = WORK - radius - 2, WORK - radius - 2
    ring = radius + WORK * 0.04
    draw.ellipse((cx - ring, cy - ring, cx + ring, cy + ring), fill=WHITE)
    draw.ellipse((cx - radius, cy - radius, cx + radius, cy + radius), fill=colour)
    glyph(draw, cx, cy, radius)
    return image


def arrows(draw, cx, cy, r):
    """Synchronizing: an upward arrow (one-way upload)."""
    w = r * 0.22
    draw.rectangle((cx - w / 2, cy - r * 0.15, cx + w / 2, cy + r * 0.55), fill=WHITE)
    draw.polygon([(cx - r * 0.5, cy + r * 0.0), (cx + r * 0.5, cy + r * 0.0), (cx, cy - r * 0.6)], fill=WHITE)


def bars(draw, cx, cy, r):
    """Paused: two bars."""
    w, h, gap = r * 0.22, r * 0.5, r * 0.16
    draw.rectangle((cx - gap - w, cy - h, cx - gap, cy + h), fill=WHITE)
    draw.rectangle((cx + gap, cy - h, cx + gap + w, cy + h), fill=WHITE)


def exclamation(draw, cx, cy, r):
    """Problem: an exclamation mark."""
    w = r * 0.24
    draw.rectangle((cx - w / 2, cy - r * 0.6, cx + w / 2, cy + r * 0.15), fill=WHITE)
    draw.ellipse((cx - w * 0.6, cy + r * 0.32, cx + w * 0.6, cy + r * 0.32 + w * 1.2), fill=WHITE)


def save(image: Image.Image, name: str) -> None:
    image.resize((SIZE, SIZE), Image.LANCZOS).save(OUT / f"{name}.png", optimize=True)


OUT.mkdir(parents=True, exist_ok=True)
save(base(), "idle")
save(badge(INFO, arrows), "synchronizing")
save(badge(WARN, bars), "paused")
save(badge(DANGER, exclamation), "problem")
print(f"tray icons written to {OUT}")
