"""Compare a native-size, open-group Electron screenshot with the approved crop."""

import argparse
import json
from pathlib import Path

import numpy as np
from PIL import Image

WIDTH, HEIGHT = 1534, 975
REGIONS = {
    "title": (0, 0, WIDTH, 52),
    "navigation": (0, 52, 113, HEIGHT),
    "conversations": (113, 52, 458, HEIGHT),
    "chat_header": (458, 52, 1145, 145),
    "messages": (458, 145, 1145, 884),
    "composer": (458, 884, 1145, HEIGHT),
    "group_information": (1145, 52, WIDTH, HEIGHT),
}
COLOR_SAMPLES = {
    "title": ((230, 12, 1100, 40), None),
    "navigation": ((12, 450, 97, 800), None),
    "conversations": ((130, 660, 440, 870), None),
    "conversation_selection": ((322, 254, 379, 267), None),
    "messages": ((475, 660, 1120, 840), None),
    "incoming": ((594, 241, 700, 249), None),
    "outgoing": ((876, 446, 1002, 453), None),
    "send": ((1052, 908, 1099, 914), (29, 111, 237)),
    "group_information": ((1170, 620, 1500, 840), None),
}


def lab(rgb):
    rgb = np.asarray(rgb, dtype=np.float64) / 255
    linear = np.where(rgb <= .04045, rgb / 12.92, ((rgb + .055) / 1.055) ** 2.4)
    matrix = np.array([
        [.4124564, .3575761, .1804375],
        [.2126729, .7151522, .0721750],
        [.0193339, .1191920, .9503041],
    ])
    xyz = (linear @ matrix.T) / [.95047, 1, 1.08883]
    t = np.where(xyz > (6 / 29) ** 3, np.cbrt(xyz), xyz / (3 * (6 / 29) ** 2) + 4 / 29)
    x, y, z = np.moveaxis(t, -1, 0)
    return np.stack((116 * y - 16, 500 * (x - y), 200 * (y - z)), axis=-1)


def chroma_factor(chroma):
    ratio = chroma ** 7
    return np.sqrt(ratio / (ratio + 25 ** 7))


def delta_e(a, b):
    l1, a1, b1 = np.moveaxis(lab(a), -1, 0)
    l2, a2, b2 = np.moveaxis(lab(b), -1, 0)
    correction = 1 + .5 * (1 - chroma_factor((np.hypot(a1, b1) + np.hypot(a2, b2)) / 2))
    c1, c2 = np.hypot(a1 * correction, b1), np.hypot(a2 * correction, b2)
    h1 = np.degrees(np.arctan2(b1, a1 * correction)) % 360
    h2 = np.degrees(np.arctan2(b2, a2 * correction)) % 360
    zero_chroma = c1 * c2 == 0
    hue_gap = h2 - h1
    wrapped_gap = np.where(hue_gap > 180, hue_gap - 360, np.where(hue_gap < -180, hue_gap + 360, hue_gap))
    dh = 2 * np.sqrt(c1 * c2) * np.sin(np.radians(np.where(zero_chroma, 0, wrapped_gap)) / 2)
    l_mean, c_mean = (l1 + l2) / 2, (c1 + c2) / 2
    hue_sum = h1 + h2
    h_mean = np.where(zero_chroma, hue_sum, np.where(
        np.abs(hue_gap) <= 180, hue_sum / 2,
        np.where(hue_sum < 360, (hue_sum + 360) / 2, (hue_sum - 360) / 2),
    ))
    angle = np.radians(h_mean)
    t = (1 - .17 * np.cos(angle - np.radians(30)) + .24 * np.cos(2 * angle)
         + .32 * np.cos(3 * angle + np.radians(6)) - .20 * np.cos(4 * angle - np.radians(63)))
    sl = 1 + .015 * (l_mean - 50) ** 2 / np.sqrt(20 + (l_mean - 50) ** 2)
    sc, sh = 1 + .045 * c_mean, 1 + .015 * c_mean * t
    rt = -2 * chroma_factor(c_mean) * np.sin(np.radians(60 * np.exp(-((h_mean - 275) / 25) ** 2)))
    lightness, chroma, hue = (l2 - l1) / sl, (c2 - c1) / sc, dh / sh
    return np.sqrt(np.maximum(0, lightness ** 2 + chroma ** 2 + hue ** 2 + rt * chroma * hue))


def pixels(array, bounds):
    left, top, right, bottom = bounds
    return array[top:bottom, left:right]


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("candidate", type=Path)
    parser.add_argument("output", type=Path)
    parser.add_argument("--mask", type=Path, required=True, help="JSON array of rect/reason entries")
    parser.add_argument("--reference", type=Path, default=Path(__file__).resolve().parents[2] /
                        "openspec/changes/desktop-chat-reference-parity/reference/chat-layout.png")
    args = parser.parse_args()
    source = Image.open(args.reference).convert("RGB")
    candidate = Image.open(args.candidate).convert("RGB")
    if source.size != (1536, 1024) or candidate.size != (WIDTH, HEIGHT):
        parser.error("expected 1536×1024 source and unscaled 1534×975 candidate")
    reference = source.crop((0, 0, WIDTH, HEIGHT))
    masked = np.zeros((HEIGHT, WIDTH), dtype=bool)
    mask = json.loads(args.mask.read_text(encoding="utf-8-sig"))
    for entry in mask:
        left, top, right, bottom = entry["rect"]
        if not entry["reason"].strip() or not (0 <= left < right <= WIDTH and 0 <= top < bottom <= HEIGHT):
            parser.error("each mask rectangle requires in-window bounds and a reason")
        pixels(masked, entry["rect"])[:] = True
    reference_rgb, candidate_rgb = np.asarray(reference), np.asarray(candidate)
    difference = delta_e(reference_rgb, candidate_rgb)
    regions = {}
    for name, bounds in REGIONS.items():
        ignored = pixels(masked, bounds)
        if np.all(ignored):
            parser.error(f"the entire {name} region is masked")
        above = pixels(difference, bounds)[~ignored] > 5
        regions[name] = {"over_5_ratio": float(above.mean()), "masked_ratio": float(ignored.mean())}
    colors = {}
    for name, (bounds, target) in COLOR_SAMPLES.items():
        measured = np.median(pixels(candidate_rgb, bounds), axis=(0, 1))
        expected = np.asarray(target) if target else np.median(pixels(reference_rgb, bounds), axis=(0, 1))
        colors[name] = {"actual": measured.tolist(), "target": expected.tolist(),
                        "delta_e": float(delta_e(expected, measured))}
    args.output.mkdir(parents=True, exist_ok=True)
    reference.save(args.output / "reference-crop.png")
    Image.blend(reference, candidate, .5).save(args.output / "overlay.png")
    gray = np.clip(difference * 25, 0, 255).astype(np.uint8)
    heatmap = np.stack((gray, np.zeros_like(gray), gray * masked), axis=-1)
    Image.fromarray(heatmap).save(args.output / "heatmap.png")
    passed = (all(value["over_5_ratio"] <= .03 for value in regions.values()) and
              all(value["delta_e"] <= 2 for value in colors.values()))
    report = {"passed": passed, "regions": regions, "colors": colors, "mask": mask}
    (args.output / "color-diff.json").write_text(json.dumps(report, ensure_ascii=False, indent=2), encoding="utf-8")
    return 0 if passed else 1


if __name__ == "__main__":
    raise SystemExit(main())
