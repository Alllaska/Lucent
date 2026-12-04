"""Builds the app-icon themes from the renders in design/logo/themes/<id>.jpg (light background, one tile each).

Each tile is cut out along its own outline (rays cast from the tile centre, anti-aliased, transparent corners),
fitted into 992 px of a 1024 canvas like the original beige icon, and written as:
  design/logo/themes/<id>.png                      1024 master
  src-tauri/icons/themes/<id>/{32x32,128x128,256x256,512x512}.png + icon.ico
  public/app-icons/<id>.png                         256 px (Settings, setup wizard, Start button)
Cerulean has no render: it is the cobalt tile recoloured to #137EA8. Black (OLED) is the obsidian render untouched. Beige is the original icon and is not touched;
every flat render but frost then gets the beige icon's diagonal light (`beige_light`), so each tile reads as a tile.
Prints each tile's colour: the matching bar themes in src/engine/ThemeEngine.ts use them.

Usage: python -P scripts/gen-app-icons.py   (needs Pillow + numpy)
"""

from pathlib import Path

import numpy as np
from PIL import Image

ROOT = Path(__file__).resolve().parent.parent
SRC = ROOT / "design" / "logo" / "themes"
RENDERS = ["obsidian", "cobalt", "purple", "teal", "frost", "rose", "orange"]
CERULEAN = (0x13, 0x7E, 0xA8)
CANVAS, TILE = 1024, 992
SIZES = [32, 128, 256, 512]


def outline_cut(rgb: np.ndarray) -> Image.Image:
    """The tile of one render as RGBA, cropped to its bounds, everything outside its outline transparent."""
    h, w, _ = rgb.shape
    p = 40
    corners = np.concatenate([rgb[:p, :p], rgb[:p, -p:], rgb[-p:, :p], rgb[-p:, -p:]]).reshape(-1, 3)
    d = np.abs(rgb - np.median(corners, axis=0)).max(axis=2)

    # Bounds from the middle row and column: the renders have stray props beside the tile, never on those lines.
    row, col = d[h // 2] > 18, d[:, w // 2] > 18
    left, right = np.argmax(row), w - 1 - np.argmax(row[::-1])
    top, bottom = np.argmax(col), h - 1 - np.argmax(col[::-1])
    cx, cy = (left + right) / 2, (top + bottom) / 2
    hw, hh = (right - left) / 2 + 2, (bottom - top) / 2 + 2

    # Edge = half the tile's own contrast with the background (soft renders have a 3-4 px ramp).
    inside = d[int(top + 0.06 * (bottom - top)) : int(top + 0.12 * (bottom - top)), int(cx - 0.3 * hw) : int(cx)]
    thr = max(14.0, 0.5 * float(np.median(inside)))

    # Rays from the box edge inward (so props outside the box never count), first sample over the threshold.
    n, steps = 2048, 1600
    theta = np.linspace(0, 2 * np.pi, n, endpoint=False)
    c, s = np.cos(theta), np.sin(theta)
    reach = np.minimum(hw / np.maximum(np.abs(c), 1e-9), hh / np.maximum(np.abs(s), 1e-9))
    t = np.linspace(1, 0, steps)[None, :] * reach[:, None]
    xs, ys = cx + t * c[:, None], cy + t * s[:, None]
    x0, y0 = np.clip(np.floor(xs).astype(int), 0, w - 2), np.clip(np.floor(ys).astype(int), 0, h - 2)
    fx, fy = xs - x0, ys - y0
    v = (d[y0, x0] * (1 - fx) * (1 - fy) + d[y0, x0 + 1] * fx * (1 - fy)
         + d[y0 + 1, x0] * (1 - fx) * fy + d[y0 + 1, x0 + 1] * fx * fy)
    hit = np.argmax(v > thr, axis=1)
    assert (hit > 0).all(), "a ray started inside the tile"
    i = np.arange(n)
    a, b = v[i, hit - 1], v[i, hit]
    r = t[i, hit - 1] + (thr - a) / (b - a) * (t[i, hit] - t[i, hit - 1])

    # JPEG noise out of the outline: circular median, then a light blur. Inset 1 px so no background edge blends in.
    pad = np.concatenate([r[-8:], r, r[:8]])
    r = np.median(np.lib.stride_tricks.sliding_window_view(pad, 17), axis=1)
    k = np.exp(-0.5 * (np.arange(-9, 10) / 3) ** 2)
    r = np.convolve(np.concatenate([r[-9:], r, r[:9]]), k / k.sum(), mode="valid") - 1.0

    l, tp = int(cx - hw), int(cy - hh)
    yy, xx = np.mgrid[tp : int(cy + hh) + 1, l : int(cx + hw) + 1]
    ang = np.mod(np.arctan2(yy - cy, xx - cx), 2 * np.pi)
    edge = np.interp(ang, np.append(theta, 2 * np.pi), np.append(r, r[0]))
    alpha = np.clip(edge - np.hypot(xx - cx, yy - cy) + 0.5, 0, 1)
    rgba = np.dstack([rgb[tp : int(cy + hh) + 1, l : int(cx + hw) + 1], alpha * 255])
    return Image.fromarray(np.round(rgba).astype(np.uint8), "RGBA")


def resize(im: Image.Image, size: tuple[int, int]) -> Image.Image:
    return im.convert("RGBa").resize(size, Image.LANCZOS).convert("RGBA")


def master(tile: Image.Image) -> Image.Image:
    scale = TILE / max(tile.size)
    fitted = resize(tile, (round(tile.width * scale), round(tile.height * scale)))
    out = Image.new("RGBA", (CANVAS, CANVAS))
    out.paste(fitted, ((CANVAS - fitted.width) // 2, (CANVAS - fitted.height) // 2))
    return out


def tile_colour(im: Image.Image) -> tuple[int, int, int]:
    """Median of the whole opaque tile with the capsule band left out: the bar's flat colour (frost and rose have a sheen)."""
    a = np.asarray(im)
    tile = a[..., 3] == 255
    tile[300:720] = False
    return tuple(int(x) for x in np.median(a[tile][:, :3], axis=0))


def recolour(im: Image.Image, src: tuple[int, int, int], dst: tuple[int, int, int]) -> Image.Image:
    """Moves the tile colour from src to dst in HSV; low-saturation highlights (the glass) keep their value."""
    hsv = lambda c: np.asarray(Image.new("RGB", (1, 1), c).convert("HSV"), dtype=np.float32)[0, 0]
    (sh, ss, sv), (dh, ds, dv) = hsv(src), hsv(dst)
    a = np.asarray(im.convert("RGB").convert("HSV"), dtype=np.float32)
    weight = np.clip(a[..., 1] / ss, 0, 1)
    a[..., 0] = np.mod(a[..., 0] + (dh - sh), 256)
    a[..., 1] = np.clip(a[..., 1] * ds / ss, 0, 255)
    a[..., 2] = np.clip(a[..., 2] * (1 + (dv / sv - 1) * weight), 0, 255)
    out = Image.fromarray(np.round(a).astype(np.uint8), "HSV").convert("RGB")
    out.putalpha(im.getchannel("A"))
    return out


M1 = np.array([[0.4122214708, 0.5363325363, 0.0514459929], [0.2119034982, 0.6806995451, 0.1073969566], [0.0883024619, 0.2817188376, 0.6299787745]])
M2 = np.array([[0.2104542553, 0.7936177850, -0.0040720770], [1.9779984951, -2.4285922050, 0.4505937099], [0.0259040371, 0.7827717662, -0.8086757660]])


def to_oklab(rgb: np.ndarray) -> np.ndarray:
    c = rgb / 255
    c = np.where(c <= 0.04045, c / 12.92, ((c + 0.055) / 1.055) ** 2.4)
    return np.cbrt(c @ M1.T) @ M2.T


def from_oklab(lab: np.ndarray) -> np.ndarray:
    c = np.clip((lab @ np.linalg.inv(M2).T) ** 3 @ np.linalg.inv(M1).T, 0, 1)
    c = np.where(c <= 0.0031308, 12.92 * c, 1.055 * c ** (1 / 2.4) - 0.055)
    return np.clip(c * 255, 0, 255)


# The original beige icon's light: its tile runs from OKLab L +0.039 at the top-left corner to -0.039 at the
# bottom-right (rows 0.964 -> 0.924, columns 0.974 -> 0.945). Frost's render has the same fall-off. Written as the
# CSS `linear-gradient(to bottom right in oklab, L + LIGHT, L - LIGHT)` draws it (top-right and bottom-left corners
# on the middle line), so the Start button's stretchable tile (SystemMenu.tsx) is the same light.
LIGHT = 0.039


def beige_light(im: Image.Image, floor: int = 0) -> Image.Image:
    """The beige icon's diagonal light on a flat render, so its tile reads as a tile on a bar of its own colour.

    `floor` (sRGB levels) first lifts a black tile: black cannot fall off any further, and OKLab L near 0 would turn
    the render's JPEG noise (0..9 levels) into a visible crosshatch, so that noise is cleared before the lift.
    """
    a = np.asarray(im, dtype=np.float64)
    rgb = a[..., :3]
    if floor:
        rgb = np.where(rgb.max(axis=-1, keepdims=True) < 10, 0, rgb) + floor
    y, x = np.mgrid[0:CANVAS, 0:CANVAS] / (CANVAS - 1)
    lab = to_oklab(np.clip(rgb, 0, 255))
    lab[..., 0] += LIGHT * (1 - x - y)
    out = np.dstack([from_oklab(lab), a[..., 3]])
    return Image.fromarray(np.round(out).astype(np.uint8), "RGBA")


def colour_to_alpha(rgb: np.ndarray, bg: np.ndarray) -> tuple[np.ndarray, np.ndarray]:
    """GIMP's colour to alpha against a per-pixel background: the least alpha whose colour, over `bg`, gives `rgb`."""
    p, t = rgb / 255, bg / 255
    need = np.where(p > t, (p - t) / np.maximum(1 - t, 1e-6), (t - p) / np.maximum(t, 1e-6))
    a = np.clip(need.max(axis=-1), 0, 1)
    c = (p - t) / np.maximum(a, 1e-6)[..., None] + t
    return np.clip(c, 0, 1) * 255, a


def capsule_mask(a: np.ndarray) -> np.ndarray:
    """Soft stadium around the capsule (its drop shadow included), from where the colour-to-alpha layer is strong.

    Leaves out what lies on the tile itself: frost's outline and sheen, beige's rim. Rows / columns need many strong
    pixels, so a thin diagonal sheen never counts.
    """
    y0, x0 = 200, 60
    strong = a[y0 : CANVAS - y0, x0 : CANVAS - x0] > 0.3
    rows = np.nonzero(strong.sum(axis=1) > 40)[0]
    cols = np.nonzero(strong[rows.min() : rows.max() + 1].sum(axis=0) > 20)[0]
    left, right = cols.min() + x0 - 36, cols.max() + x0 + 36
    top, bottom = rows.min() + y0 - 36, rows.max() + y0 + 90
    cx, cy, hx, hy = (left + right) / 2, (top + bottom) / 2, (right - left) / 2, (bottom - top) / 2
    rad = min(hx, hy)
    yy, xx = np.mgrid[0:CANVAS, 0:CANVAS]
    qx, qy = np.abs(xx - cx) - (hx - rad), np.abs(yy - cy) - (hy - rad)
    d = np.hypot(np.maximum(qx, 0), np.maximum(qy, 0)) + np.minimum(np.maximum(qx, qy), 0) - rad
    t = np.clip(0.5 - d / 36, 0, 1)
    return t * t * (3 - 2 * t)


def capsule_layer(im: Image.Image) -> Image.Image:
    """The capsule alone (transparent around it) for the Start button: its tile is drawn in CSS so it can stretch."""
    bg = np.asarray(beige_light(Image.new("RGBA", (CANVAS, CANVAS), tile_colour(im) + (255,))), dtype=np.float64)[..., :3]
    a = np.asarray(im, dtype=np.float64)
    rgb, alpha = colour_to_alpha(a[..., :3], bg)
    alpha = alpha * capsule_mask(alpha) * a[..., 3] / 255
    out = Image.fromarray(np.round(np.dstack([rgb, alpha * 255])).astype(np.uint8), "RGBA")
    # Self-check: over the lit tile it gives the icon back.
    back = Image.fromarray(bg.astype(np.uint8), "RGB").convert("RGBA")
    back.alpha_composite(out)
    inner = np.asarray(back, dtype=np.float64)[300:720, 160:864, :3] - a[300:720, 160:864, :3]
    assert np.abs(inner).mean() < 2.5, f"capsule layer drifts {np.abs(inner).mean():.2f}"
    return out


def write(theme: str, im: Image.Image) -> None:
    im.save(SRC / f"{theme}.png")
    folder = ROOT / "src-tauri" / "icons" / "themes" / theme
    folder.mkdir(parents=True, exist_ok=True)
    sized = {n: resize(im, (n, n)) for n in SIZES}
    for n, small in sized.items():
        small.save(folder / f"{n}x{n}.png")
    ico = [resize(im, (n, n)) for n in (16, 24, 32, 48, 64)] + [sized[256]]
    ico[-1].save(folder / "icon.ico", format="ICO", sizes=[x.size for x in ico], append_images=ico[:-1])
    sized[256].save(ROOT / "public" / "app-icons" / f"{theme}.png")
    resize(capsule_layer(im), (256, 256)).save(ROOT / "public" / "app-icons" / f"{theme}-capsule.png")


def main() -> None:
    masters = {}
    for theme in RENDERS:
        rgb = np.asarray(Image.open(SRC / f"{theme}.jpg").convert("RGB"), dtype=np.float32)
        masters[theme] = master(outline_cut(rgb))
    masters["cerulean"] = recolour(masters["cobalt"], tile_colour(masters["cobalt"]), CERULEAN)
    # OLED black: the obsidian render as it is, a true #000 tile (its JPEG noise cleared), no light.
    o = np.asarray(masters["obsidian"]).copy()
    o[..., :3][o[..., :3].max(axis=-1) < 10] = 0
    masters["black"] = Image.fromarray(o, "RGBA")
    # Frost's render already has its own light; the flat ones get the beige icon's.
    for theme in masters:
        if theme not in ("frost", "black"):
            # Obsidian becomes a very dark graphite tile, the only way its light can show.
            masters[theme] = beige_light(masters[theme], 20 if theme == "obsidian" else 0)

    probe = np.array([[12.0, 200.0, 99.0], [250.0, 3.0, 40.0]])
    assert np.abs(from_oklab(to_oklab(probe)) - probe).max() < 0.01, "OKLab round trip"
    for theme, im in masters.items():
        a = np.asarray(im)[..., 3]
        assert a[0, 0] == 0 and a[CANVAS // 2, CANVAS // 2] == 255, f"{theme}: cut-out failed"
        write(theme, im)
        print(theme, "#%02X%02X%02X" % tile_colour(im))
    # Beige keeps its original icon files; only its capsule layer is made here.
    beige = Image.open(ROOT / "design" / "logo" / "lucent-icon-1024.png").convert("RGBA")
    resize(capsule_layer(beige), (256, 256)).save(ROOT / "public" / "app-icons" / "beige-capsule.png")


if __name__ == "__main__":
    main()
