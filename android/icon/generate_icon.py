#!/usr/bin/env python3
"""Generate the Android launcher icon at legacy mipmap densities, plus
adaptive-icon layers (mipmap-anydpi-v26) for Android 8+.

Design: a portrait white document with a folded corner as the background,
a near-black brown ring gear (16 teeth, no bolt holes - deliberately
unlike the Rust logo's gear) in front of it, a thin glowing purple
lightning line wrapped around the gear, and black "PDF" letters across
the gear, upright so they read at a glance, with a white halo where they
cross the dark ring. The letters carry slab serifs: slabs at the stem
ends of P, D and F, and downward serif ticks at the ends of F's two arms.
Everything is drawn in code (no external assets). Drawn at 4x and
downscaled for anti-aliasing.

Usage:  python3 android/icon/generate_icon.py
Output: android/res/mipmap-<density>/ic_launcher.png
"""
import math
from pathlib import Path

from PIL import Image, ImageDraw, ImageFilter

BASE = 192          # design grid; all coordinates below are in this space
SS = 4              # supersampling factor
DENSITIES = {
    "mdpi": 48,
    "hdpi": 72,
    "xhdpi": 96,
    "xxhdpi": 144,
    "xxxhdpi": 192,
}

SCALE = 0.90        # whole design scaled to this and centred, so the
                    # document keeps a margin and is not clipped by
                    # launcher rendering/masks

RUST = (82, 50, 30, 255)         # gear (錆びた茶色、暗所の見え方)
DOC = (255, 255, 255, 255)       # page (white)
DOC_EDGE = (154, 123, 79, 255)   # document outline (muted bronze, so the
                                # white page reads on a white background)
FOLD = (232, 232, 232, 255)      # folded corner (light gray)
BLACK = (20, 20, 20, 255)        # PDF letters


# Tooth profile measured from the Rust logo: (fraction of one pitch from
# the valley centre to the peak centre, height fraction valley->peak).
# The teeth are rounded triangles - nearly straight flanks rounding into
# both the valley and the peak - not trapezoids.
TOOTH_PROFILE = (
    (0.000, 0.000), (0.075, 0.044), (0.125, 0.174), (0.175, 0.304),
    (0.225, 0.435), (0.275, 0.565), (0.325, 0.696), (0.375, 0.826),
    (0.425, 0.957), (0.475, 1.000), (0.500, 1.000),
)


def gear_points(cx: float, cy: float, r_out: float, r_root: float,
                teeth: int, k: float) -> list[tuple[float, float]]:
    """Silhouette of a gear following TOOTH_PROFILE, a tooth centred at the top."""
    pts: list[tuple[float, float]] = []
    pitch = 2 * math.pi / teeth
    # One pitch, valley to valley: the profile and its mirror.
    half = [(frac, r_root + h * (r_out - r_root)) for frac, h in TOOTH_PROFILE]
    profile = half + [(1 - frac, r) for frac, r in reversed(half[:-1])]
    for i in range(teeth):
        a0 = -math.pi / 2 - pitch / 2 + i * pitch
        for frac, r in profile:
            a = a0 + frac * pitch
            pts.append(((cx + r * math.cos(a)) * k, (cy + r * math.sin(a)) * k))
    return pts


def pdf_text_mask(k: float) -> Image.Image:
    """Mask of the 'PDF' letters, drawn horizontally so they read upright
    at a glance (render() scales and centres it on the gear).

    Letterforms lean toward the Rust logo's R: heavy strokes, rounded
    bowls on the P and D, and slab serifs - slabs at both ends of each
    stem (P, D, F) and downward ticks at the ends of F's arms. Drawn as a
    mask (glyphs white, counters black) so the bowls can be cut out
    cleanly. Stems are drawn LAST, as polygons, so a counter cut can never
    leave a seam line inside a bowl (the old rect redraw left a 1px gap
    inside the D).
    """
    big = BASE * SS
    mask = Image.new("L", (big, big), 0)
    d = ImageDraw.Draw(mask)

    def r(x0, y0, x1, y1, v):
        # Polygon fill: covers the full span exactly (PIL rectangles are
        # endpoint-inclusive and left a hairline when redrawing over a cut).
        d.polygon([(x0 * k, y0 * k), (x1 * k, y0 * k),
                   (x1 * k, y1 * k), (x0 * k, y1 * k)], fill=v)

    def e(x0, y0, x1, y1, v):
        d.ellipse([x0 * k, y0 * k, x1 * k - 1, y1 * k - 1], fill=v)

    def stem(x, top, bot, s, ext, t):
        """Vertical stem with a slab serif at each end (Rust-R style)."""
        r(x, top, x + s, bot, 255)
        r(x - ext, top, x + s + ext, top + t, 255)        # top slab
        r(x - ext, bot - t, x + s + ext, bot, 255)        # bottom slab

    top, bot = 72, 120           # cap height 48 (letters shrunk a little)
    s = 12                       # stroke width
    w = 32                       # letter width
    gap = 9
    ext = 5                      # serif slab overhang on each side
    t = 6                        # serif slab thickness
    # The row spans from P's left slab to F's right edge; centre that span.
    x = 96 - (3 * w + 2 * gap + ext) / 2 + ext

    # P: rounded bowl first, counter cut, stem (with serifs) last.
    bh = 32                      # bowl height
    rp = 14                      # bowl corner radius
    r(x, top, x + w - rp, top + bh, 255)
    e(x + w - 2 * rp, top, x + w, top + bh, 255)
    r(x + s, top + s, x + w - rp, top + bh - s, 0)
    e(x + w - 2 * rp + s, top + s, x + w - s, top + bh - s, 0)
    stem(x, top, bot, s, ext, t)
    x += w + gap

    # D: bowl rect + one big ellipse (its box pokes 4 units left of the
    # stem; that strip is cleared - no other letter reaches into it),
    # counter cut the same way, stem (with serifs) last.
    rh = 18                      # horizontal radius of the bowl curve
    r(x, top, x + w - rh, bot, 255)
    e(x + w - 2 * rh, top, x + w, bot, 255)
    r(x - (2 * rh - w), top, x, bot, 0)                  # clear the bulge
    r(x + s, top + s, x + w - rh, bot - s, 0)
    e(x + w - 2 * rh + s, top + s, x + w - s, bot - s, 0)
    stem(x, top, bot, s, ext, t)
    x += w + gap

    # F: arms first (with downward serif ticks at their right ends),
    # stem (with serifs) last.
    mid = top + 19
    mw = w - 5                   # middle arm is shorter
    drop = 5                     # serif tick length below an arm
    r(x, top, x + w, top + s, 255)
    r(x + w - t, top, x + w, top + s + drop, 255)         # top-right serif
    r(x, mid, x + mw, mid + s, 255)
    r(x + mw - t, mid, x + mw, mid + s + drop, 255)       # mid-right serif
    stem(x, top, bot, s, ext, t)

    return mask


def render(px: int, seed: int = 2024) -> Image.Image:
    big = BASE * SS
    img = Image.new("RGBA", (big, big), (0, 0, 0, 0))
    d = ImageDraw.Draw(img)
    k = big / BASE

    # Background: portrait white document with a folded top-right corner.
    # Drawn twice: the bronze silhouette first, then the white document
    # inset by t, which leaves a crisp outline so the page edge reads on a
    # white background.
    x0, y0, x1, y1 = 34, 12, 158, 180
    fold = 26
    t = 1.6                      # outline thickness
    diag = 0.41 * t              # fold diagonal's inset shift (t*(sqrt2-1))
    d.polygon(
        [(x0 * k, y0 * k), ((x1 - fold) * k, y0 * k), (x1 * k, (y0 + fold) * k),
         (x1 * k, y1 * k), (x0 * k, y1 * k)],
        fill=DOC_EDGE,
    )
    d.polygon(
        [((x0 + t) * k, (y0 + t) * k), ((x1 - fold - diag) * k, (y0 + t) * k),
         ((x1 - t) * k, (y0 + fold + diag) * k), ((x1 - t) * k, (y1 - t) * k),
         ((x0 + t) * k, (y1 - t) * k)],
        fill=DOC,
    )
    d.polygon(
        [((x1 - fold - diag) * k, (y0 + t) * k), ((x1 - fold - diag) * k, (y0 + fold + diag) * k),
         ((x1 - t) * k, (y0 + fold + diag) * k)],
        fill=FOLD,
    )

    # Foreground: the ring gear, centred a little below the middle.
    # Sixteen deeper teeth and no bolt holes keep it clearly distinct
    # from the Rust logo's gear. The white page shows through the hole.
    cx, cy, r_out, r_root, hole = 96, 102, 60, 50, 44.3
    gear_mask = Image.new("L", (big, big), 0)
    gd = ImageDraw.Draw(gear_mask)
    gd.polygon(gear_points(cx, cy, r_out, r_root, 16, k), fill=255)
    gd.ellipse([(cx - hole) * k, (cy - hole) * k,
                (cx + hole) * k - 1, (cy + hole) * k - 1], fill=0)
    # Realistic lightning running around the gear, coiled in 3D: each
    # arc follows the ring (near side over the gear, far side occluded
    # by it) but its path is fractal-jagged, with short branches
    # splitting off. Drawn in passes - wide faint purple, then the
    # bolt, then a near-white core - for the electric glow. A fixed
    # seed keeps the icon identical between generations.
    import random

    rng = random.Random(seed)

    def jagged(points, roughness, depth=4):
        """Midpoint-displacement fractal between the given points."""
        if depth == 0:
            return points
        out = [points[0]]
        for (x0, y0), (x1, y1) in zip(points, points[1:]):
            mx, my = (x0 + x1) / 2, (y0 + y1) / 2
            dx, dy = x1 - x0, y1 - y0
            length = math.hypot(dx, dy) or 1.0
            offset = rng.gauss(0, roughness * length)
            out.append((mx - dy / length * offset, my + dx / length * offset))
            out.append((x1, y1))
        return jagged(out, roughness * 0.55, depth - 1)

    bolt_back = Image.new("RGBA", (big, big), (0, 0, 0, 0))
    bolt = Image.new("RGBA", (big, big), (0, 0, 0, 0))
    core = Image.new("RGBA", (big, big), (0, 0, 0, 0))
    layers = {
        "back": ImageDraw.Draw(bolt_back),
        "front": ImageDraw.Draw(bolt),
        "core": ImageDraw.Draw(core),
    }

    def draw_bolt(points, near):
        """One jagged bolt path with glow passes and branches."""
        side = "front" if near else "back"
        base_alpha = 255 if near else 150
        for layer, colour, width in (
            (side, (147, 51, 234, base_alpha // 3), 5.0),
            (side, (168, 85, 247, base_alpha), 2.4),
            ("core" if near else side, (243, 232, 255, base_alpha), 1.0),
        ):
            layers[layer].line(
                points, fill=colour, width=max(1, round(width * k))
            )
        # Branches: short jagged offshoots from random points along the
        # bolt, angled away from its direction, thinner and dimmer.
        for _ in range(3):
            i = rng.randrange(4, len(points) - 4)
            x0, y0 = points[i]
            x1, y1 = points[i + 2]
            angle = math.atan2(y1 - y0, x1 - x0) + rng.choice((-1, 1)) * rng.uniform(0.5, 1.0)
            length = rng.uniform(10, 20) * k
            end = (x0 + length * math.cos(angle), y0 + length * math.sin(angle))
            branch = jagged([(x0, y0), end], 0.22, depth=3)
            layers[side].line(
                branch, fill=(168, 85, 247, base_alpha * 2 // 3),
                width=max(1, round(1.4 * k)),
            )
            layers["core" if near else side].line(
                branch, fill=(243, 232, 255, base_alpha * 2 // 3),
                width=max(1, round(0.7 * k)),
            )

    # Three arcs coiled around the ring: the radius oscillates as each
    # arc wraps over the tube, and near/far stretches split by depth.
    ring_r, tube_r = 52.0, 6.0
    for start_deg, end_deg, turns in ((-170, -50, 1.6), (-30, 70, 1.4), (90, 175, 1.2)):
        samples = []
        steps = 24
        for i in range(steps + 1):
            t = i / steps
            theta = math.radians(start_deg + (end_deg - start_deg) * t)
            phase = turns * 2 * math.pi * t
            r = ring_r + tube_r * math.cos(phase)
            depth = math.sin(phase)
            samples.append((
                ((cx + r * math.cos(theta)) * k,
                 (cy + r * math.sin(theta)) * k),
                depth,
            ))
        # Split into near/far runs so occlusion applies per stretch.
        run, run_near = [samples[0][0]], samples[0][1] > 0
        for point, depth in samples[1:]:
            if (depth > 0) != run_near and len(run) > 2:
                draw_bolt(jagged(run, 0.16), run_near)
                run, run_near = [run[-1]], depth > 0
            run.append(point)
        if len(run) > 2:
            draw_bolt(jagged(run, 0.16), run_near)

    glow_back = bolt_back.filter(ImageFilter.GaussianBlur(radius=2.4 * k))
    img.alpha_composite(glow_back)
    img.alpha_composite(bolt_back)
    img.paste(RUST, (0, 0), gear_mask)
    glow = bolt.filter(ImageFilter.GaussianBlur(radius=2.4 * k))
    img.alpha_composite(glow)
    img.alpha_composite(bolt)
    img.alpha_composite(core)

    # Letters across the gear, scaled down so the ring frames them, with a
    # white halo (the letter mask pasted at offsets on two circles) where
    # they cross the dark ring. On the white page the halo is invisible.
    scale = 0.78
    text = pdf_text_mask(k)
    small = text.resize((round(big * scale), round(big * scale)), Image.LANCZOS)
    shifted = Image.new("L", (big, big), 0)
    # The letter centre in the mask is design (96, 96); land it on (cx, cy).
    shifted.paste(small, (round(cx * k - 96 * k * scale),
                          round(cy * k - 96 * k * scale)))
    halo = Image.new("L", (big, big), 0)
    for radius in (1.6, 2.4):
        for i in range(32):
            a = 2 * math.pi * i / 32
            halo.paste(shifted, (round(radius * k * math.cos(a)),
                                 round(radius * k * math.sin(a))), shifted)
    img.paste(DOC, (0, 0), halo)
    img.paste(BLACK, (0, 0), shifted)

    # Shrink the whole design around the centre, leaving a transparent
    # margin so the document sits inside the canvas instead of on its edge.
    shrunk = img.resize((round(big * SCALE), round(big * SCALE)), Image.LANCZOS)
    canvas = Image.new("RGBA", (big, big), (0, 0, 0, 0))
    off = (big - shrunk.width) // 2
    canvas.alpha_composite(shrunk, (off, off))
    img = canvas

    return img.resize((px, px), Image.LANCZOS)


ADAPTIVE_PX = 432        # 108dp canvas at xxxhdpi
ADAPTIVE_DESIGN = 288    # design square inside the canvas


def render_adaptive() -> tuple[Image.Image, Image.Image]:
    """(background, foreground) layers for the adaptive icon.

    The background is a solid square in the gear's near-black brown, so
    the white document reads against it and launcher masks crop to brown
    corners. The foreground is the design (document + gear) scaled into
    the central safe zone.
    """
    big = ADAPTIVE_PX * SS
    design_big = ADAPTIVE_DESIGN * SS
    background = Image.new("RGBA", (big, big), RUST)
    foreground = Image.new("RGBA", (big, big), (0, 0, 0, 0))
    design = render(BASE * SS).resize((design_big, design_big), Image.LANCZOS)
    off = (big - design_big) // 2
    foreground.alpha_composite(design, (off, off))
    return (background.resize((ADAPTIVE_PX, ADAPTIVE_PX), Image.LANCZOS),
            foreground.resize((ADAPTIVE_PX, ADAPTIVE_PX), Image.LANCZOS))


def main() -> None:
    here = Path(__file__).resolve().parent
    res = here.parent / "res"
    for name, px in DENSITIES.items():
        out_dir = res / f"mipmap-{name}"
        out_dir.mkdir(parents=True, exist_ok=True)
        out = out_dir / "ic_launcher.png"
        render(px).save(out, optimize=True)
        print(f"wrote {out.relative_to(here.parent.parent)} ({px}x{px})")
    background, foreground = render_adaptive()
    layer_dir = res / "mipmap-xxxhdpi"
    background.save(layer_dir / "ic_launcher_background.png", optimize=True)
    foreground.save(layer_dir / "ic_launcher_foreground.png", optimize=True)
    print("wrote adaptive layers (432x432)")
    # Desktop assets: a 256px PNG (the window icon, decoded at startup by
    # desktop/src/main.rs) and a multi-size ICO (embedded into the Windows
    # exe by desktop/build.rs via winresource).
    assets = here.parent.parent / "desktop" / "assets"
    assets.mkdir(parents=True, exist_ok=True)
    icon256 = render(256)
    icon256.save(assets / "app_icon.png", optimize=True)
    icon256.save(
        assets / "app_icon.ico",
        format="ICO",
        sizes=[(s, s) for s in (16, 20, 24, 32, 40, 48, 64, 128, 256)],
    )
    print("wrote desktop assets (app_icon.png, app_icon.ico)")


if __name__ == "__main__":
    main()
