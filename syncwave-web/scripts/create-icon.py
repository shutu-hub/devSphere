"""Generate the Windows app icon from the shared Syncwave brand symbol."""

from pathlib import Path

from PIL import Image


assets = Path(__file__).resolve().parents[1] / "assets"
symbol = Image.open(assets / "workspace-brand-symbol.png").convert("RGBA")
alpha = symbol.getchannel("A").point(lambda opacity: opacity if opacity > 2 else 0)
symbol.putalpha(alpha)
bounds = alpha.getbbox()
if bounds is None:
    raise ValueError("The brand symbol has no visible pixels.")
symbol = symbol.crop(bounds)
symbol.thumbnail((224, 224), Image.Resampling.LANCZOS)

icon = Image.new("RGBA", (256, 256))
icon.alpha_composite(symbol, ((icon.width - symbol.width) // 2, (icon.height - symbol.height) // 2))
icon.save(assets / "icon.png", optimize=True)
icon.save(assets / "icon.ico", sizes=[(size, size) for size in (16, 24, 32, 48, 64, 128, 256)])
