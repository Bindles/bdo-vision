"""Prepare the spike's dictionary and fixtures (P0 only, no shipping code)."""

from pathlib import Path

from PIL import Image, ImageDraw, ImageFont

lines = open("models/inference.yml", encoding="utf-8").read().splitlines()
start = next(i for i, line in enumerate(lines) if line.strip() == "character_dict:")
chars = []
for line in lines[start + 1 :]:
    if not line.startswith("  - "):
        break
    value = line[4:]
    if len(value) >= 2 and value[0] == "'" and value[-1] == "'":
        value = value[1:-1].replace("''", "'")
    elif len(value) >= 2 and value[0] == '"' and value[-1] == '"':
        value = value[1:-1]
    chars.append(value if value else " ")
with open("models/dict.txt", "w", encoding="utf-8") as handle:
    handle.write("\n".join(chars) + "\n")
print("dictionary", len(chars))

# Real row if the private fixture exists; otherwise a deterministic fallback so
# a clean checkout can still run the documented spike command.
fixture_path = Path("../../tests/fixtures/item-drop-log.png")
font = ImageFont.truetype("C:/Windows/Fonts/segoeui.ttf", 34)
if fixture_path.exists():
    fixture = Image.open(fixture_path).convert("RGB")
    print("fixture: real item-drop row")
else:
    fixture = Image.new("RGB", (760, 160), (12, 12, 12))
    ImageDraw.Draw(fixture).text(
        (12, 52), "You have obtained Black Stone x10", font=font, fill=(236, 236, 230)
    )
    print("fixture: synthetic fallback (private item-drop row absent)")
fixture.crop((0, 52, fixture.size[0], 112)).save("models/fixture-tight.png")
fixture.crop((0, 40, fixture.size[0], 130)).save("models/fixture-row.png")

# Synthetic line: a control with no game UI noise.
image = Image.new("RGB", (760, 64), (12, 12, 12))
draw = ImageDraw.Draw(image)
text = "You have obtained Black Stone x10"
draw.text((12, 12), text, font=font, fill=(236, 236, 230))
image.save("models/synthetic.png")

# Six distinct rows for the frame bench (480x48, the recognizer's input shape).
rows = [
    "Black Stone x 10",
    "Cron Stone x 5",
    "Memory Fragment x 2",
    "Sharp Black Crystal Shard x 3",
    "Elixir of Demihuman Hunt x 4",
    "Ancient Iron Coin x 1",
]
rows.append("Ancient Iron Coin x 7")
row_font = ImageFont.truetype("C:/Windows/Fonts/segoeui.ttf", 28)
for index, row in enumerate(rows):
    image = Image.new("RGB", (480, 48), (12, 12, 12))
    ImageDraw.Draw(image).text((10, 7), row, font=row_font, fill=(236, 236, 230))
    image.save(f"models/row-{index}.png")
print("fixtures", fixture.size, "synthetic 760x64", "rows", len(rows))
