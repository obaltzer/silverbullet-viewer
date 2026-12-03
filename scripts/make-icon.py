"""Generate a neutral 1024x1024 source icon (an open book glyph on a rounded square)."""
import sys
from PIL import Image, ImageDraw
S = 1024
img = Image.new("RGBA", (S, S), (0, 0, 0, 0))
d = ImageDraw.Draw(img)
d.rounded_rectangle([40, 40, S - 40, S - 40], radius=200, fill=(38, 52, 74))
# two pages
d.polygon([(200, 300), (500, 360), (500, 800), (200, 740)], fill=(240, 236, 226))
d.polygon([(824, 300), (524, 360), (524, 800), (824, 740)], fill=(240, 236, 226))
for i in range(4):
    y = 430 + i * 80
    d.line([(250, y), (450, y + 36)], fill=(150, 160, 175), width=18)
    d.line([(774, y), (574, y + 36)], fill=(150, 160, 175), width=18)
img.save(sys.argv[1])
