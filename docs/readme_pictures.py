"""Finish the README pictures drawn by src/shots.rs. Everything shown is invented.

    python docs/readme_pictures.py <EMANCIPATED_SHOTS folder> <clip.mp4>

Needs Pillow and PyAV, which Studio's own Python has.
"""
import sys
from pathlib import Path

import av
from PIL import Image, ImageDraw, ImageFilter, ImageFont

shots, clip = Path(sys.argv[1]), sys.argv[2]
out = Path(__file__).parent / 'pictures'
out.mkdir(exist_ok=True)
Z = 1.5
ORANGE, INK = (255, 122, 26), (244, 242, 238)


def font(size, bold=False):
    return ImageFont.truetype('segoeuib.ttf' if bold else 'segoeui.ttf', round(size * Z))


def load(name):
    head, _, data = (shots / f'{name}.rgba').read_bytes().partition(b'\n')
    return Image.frombytes('RGBA', tuple(map(int, head.split())), data)


def rounded(size, radius):
    big = Image.new('L', (size[0] * 4, size[1] * 4))
    ImageDraw.Draw(big).rounded_rectangle((0, 0, big.width - 1, big.height - 1), radius * 4, fill=255)
    return big.resize(size, Image.LANCZOS)


def save(name, img, radius=18):
    img = img.convert('RGBA')
    img.putalpha(rounded(img.size, radius))
    img.save(out / f'{name}.webp', quality=90, method=6)


def freebird():
    """A made-up photo app, with Freebird's arrow, card and bar over it."""
    w, h = 1860, 1125
    scene = Image.linear_gradient('L').rotate(90).resize((w, h))
    scene = Image.composite(Image.new('RGB', (w, h), (54, 38, 66)), Image.new('RGB', (w, h), (22, 40, 62)), scene)
    box = (210, 130, 1650, 960)
    shade = Image.new('L', (w, h))
    ImageDraw.Draw(shade).rounded_rectangle((210, 150, 1650, 985), 24, fill=170)
    scene.paste((0, 0, 0), mask=shade.filter(ImageFilter.GaussianBlur(30)))
    app = Image.new('RGB', (box[2] - box[0], box[3] - box[1]), (243, 243, 245))
    d = ImageDraw.Draw(app)
    d.text((28, 14), 'Photo Desk  ·  harbor-light.png', font=font(14), fill=(70, 70, 76))
    for i, c in enumerate(((196, 196, 202), (196, 196, 202), (226, 104, 92))):
        d.ellipse((1330 + i * 34, 20, 1350 + i * 34, 40), fill=c)
    d.rectangle((0, 62, app.width, 126), fill=(255, 255, 255))
    x, crop = 30, None
    for label in ('Open', 'Undo', 'Rotate', 'Crop', 'Light', 'Color', 'Share'):
        wide = d.textlength(label, font=font(14)) + 44
        d.rounded_rectangle((x, 73, x + wide, 115), 10, fill=(238, 238, 241))
        d.text((x + wide / 2, 93), label, font=font(14), fill=(40, 40, 46), anchor='mm')
        if label == 'Crop':
            crop = (box[0] + int(x + wide / 2), box[1] + 118)
        x += wide + 14
    d.rectangle((0, 126, app.width, app.height), fill=(228, 228, 232))
    photo = Image.open(shots / 'studio.png').convert('RGB').resize((650, 650), Image.LANCZOS)
    app.paste(photo, (720 - 325, 146))
    scene.paste(app, box[:2], rounded(app.size, 20))

    # Drawn at four times the size for smooth edges, as in native/desktop.cpp.
    marks = Image.new('RGBA', (w * 2, h * 2))
    d = ImageDraw.Draw(marks)
    tail, tip = (crop[0] + 190, crop[1] + 165), (crop[0] + 6, crop[1] + 6)
    dx, dy = tip[0] - tail[0], tip[1] - tail[1]
    n = (dx * dx + dy * dy) ** 0.5
    ux, uy, k = dx / n, dy / n, 24 * Z
    wings = [(tip[0] - k * (ux - uy * .6), tip[1] - k * (uy + ux * .6)), tip,
             (tip[0] - k * (ux + uy * .6), tip[1] - k * (uy - ux * .6))]
    for color, width in (((0, 0, 0, 150), 9 * Z), ((*ORANGE, 255), 5 * Z)):
        for line in ((tail, tip), wings):
            line = [(a * 2, b * 2) for a, b in line]
            d.line(line, fill=color, width=round(width * 2), joint='curve')
            for a, b in line:
                r = width
                d.ellipse((a - r, b - r, a + r, b + r), fill=color)
    marks = marks.resize((w, h), Image.LANCZOS)
    scene.paste(marks, mask=marks)
    d = ImageDraw.Draw(scene)
    label = 'Click Crop'
    wide = d.textlength(label, font=font(17, True)) + 24
    at = (tail[0] - wide / 2, tail[1] + 6)
    d.rectangle((*at, at[0] + wide, at[1] + 46), fill=ORANGE)
    d.text((at[0] + wide / 2, at[1] + 22), label, font=font(17, True), fill=(12, 12, 15), anchor='mm')

    text = 'Choose Crop, then drag a corner to frame the lighthouse.'
    wide = int(d.textlength(text, font=font(16)) + 54)
    card = Image.new('RGB', (wide, 112), (21, 21, 25))
    c = ImageDraw.Draw(card)
    c.rounded_rectangle((0, 0, wide - 1, 111), 24, outline=(58, 58, 67), width=2)
    c.ellipse((25, 24, 34, 33), fill=ORANGE)
    c.text((42, 16), 'Freebird', font=font(12, True), fill=ORANGE)
    c.text((26, 50), text, font=font(16), fill=INK)
    scene.paste(card, ((w - wide) // 2, 30), rounded(card.size, 24))

    # The app cuts its window to this outline.
    bar = load('freebird')
    mask = Image.new('L', bar.size)
    mask.paste(rounded((bar.width, 66), 33), (0, bar.height - 66))
    mask.paste(255, ((bar.width - 57) // 2, 0), rounded((57, 57), 28))
    scene.paste(bar.convert('RGB'), ((w - bar.width) // 2, h - bar.height - 10), mask)
    save('freebird', scene)


for name in ('home', 'chat', 'agent', 'models', 'studio', 'video', 'import', 'light', 'freebird-setup'):
    save(name, load(name))
freebird()
frames = [f.to_image().resize((624, 360), Image.LANCZOS) for f in av.open(clip).decode(video=0)][::2]
frames[0].save(out / 'clip.webp', save_all=True, append_images=frames[1:], duration=83, loop=0, quality=70, method=4)
Image.open(shots / 'studio.png').convert('RGB').resize((720, 720), Image.LANCZOS).save(out / 'lighthouse.webp', quality=88)
for p in sorted(out.iterdir()):
    print(p.name, p.stat().st_size // 1024, 'KB')
