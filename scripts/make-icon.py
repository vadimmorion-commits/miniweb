# Рисует значок miniweb (белая «m» на синем квадрате) и складывает его в crates/shell/icon.res,
# который компоновщик MSVC вшивает в exe. Ничего, кроме стандартной библиотеки, не нужно.
# Запуск: python -I scripts/make-icon.py [куда-сохранить-картинку.png]
import math
import os
import struct
import sys
import zlib

SIZES = [16, 20, 24, 32, 40, 48, 64, 256]
TOP, BOTTOM = (0x2F, 0x7D, 0xF6), (0x4B, 0x35, 0xC4)
# Как рисуется «m»: три ножки и две дуги, в долях стороны значка.
STEMS = [((0.27, 0.39), (0.27, 0.72)), ((0.50, 0.475), (0.50, 0.72)), ((0.73, 0.475), (0.73, 0.72))]
ARCS = [(0.385, 0.475), (0.615, 0.475)]
RADIUS = 0.115
CORNER = 0.22


def to_segment(x, y, a, b):
    dx, dy = b[0] - a[0], b[1] - a[1]
    t = max(0.0, min(1.0, ((x - a[0]) * dx + (y - a[1]) * dy) / (dx * dx + dy * dy)))
    return math.hypot(x - a[0] - t * dx, y - a[1] - t * dy)


def letter(x, y, half):
    if any(to_segment(x, y, a, b) <= half for a, b in STEMS):
        return True
    return any(y <= cy and abs(math.hypot(x - cx, y - cy) - RADIUS) <= half for cx, cy in ARCS)


def square(x, y):
    nx, ny = max(CORNER - x, 0, x - (1 - CORNER)), max(CORNER - y, 0, y - (1 - CORNER))
    return math.hypot(nx, ny) <= CORNER


def draw(size):
    """Строки точек RGBA сверху вниз, со сглаживанием."""
    steps = 4
    # На мелких значках линия не тоньше, чем почти две точки.
    half = max(0.105, 1.8 / size) / 2
    rows = []
    for row in range(size):
        line = []
        for col in range(size):
            inside = white = 0
            for i in range(steps):
                for j in range(steps):
                    x, y = (col + (i + 0.5) / steps) / size, (row + (j + 0.5) / steps) / size
                    if square(x, y):
                        inside += 1
                        white += letter(x, y, half)
            if not inside:
                line.append((0, 0, 0, 0))
                continue
            k, w = (row + 0.5) / size, white / inside
            colour = tuple(round((TOP[c] * (1 - k) + BOTTOM[c] * k) * (1 - w) + 255 * w) for c in range(3))
            line.append((*colour, round(255 * inside / steps ** 2)))
        rows.append(line)
    return rows


def png(rows):
    size = len(rows)
    raw = b''.join(b'\0' + bytes(v for p in line for v in p) for line in rows)
    chunk = lambda kind, data: struct.pack('>I', len(data)) + kind + data + struct.pack('>I', zlib.crc32(kind + data))
    return b'\x89PNG\r\n\x1a\n' + chunk(b'IHDR', struct.pack('>IIBBBBB', size, size, 8, 6, 0, 0, 0)) + chunk(b'IDAT', zlib.compress(raw, 9)) + chunk(b'IEND', b'')


def dib(rows):
    """Картинка значка в старом виде: заголовок, точки BGRA снизу вверх, пустая маска."""
    size = len(rows)
    header = struct.pack('<IiiHHIIiiII', 40, size, size * 2, 1, 32, 0, 0, 0, 0, 0, 0)
    pixels = b''.join(bytes((p[2], p[1], p[0], p[3])) for line in reversed(rows) for p in line)
    return header + pixels + bytes((size + 31) // 32 * 4 * size)


def resource(kind, name, data):
    head = struct.pack('<IIHHHHIHHII', len(data), 32, 0xFFFF, kind, 0xFFFF, name, 0, 0x1030, 0x0409, 0, 0)
    return head + data + bytes(-len(data) % 4)


def main():
    out = resource(0, 0, b'')[:8] + struct.pack('<HHHH', 0xFFFF, 0, 0xFFFF, 0) + bytes(16)
    group = struct.pack('<HHH', 0, 1, len(SIZES))
    for number, size in enumerate(SIZES, 1):
        rows = draw(size)
        image = png(rows) if size >= 256 else dib(rows)
        out += resource(3, number, image)
        group += struct.pack('<BBBBHHIH', size % 256, size % 256, 0, 0, 1, 32, len(image), number)
        if size == 256 and len(sys.argv) > 1:
            with open(sys.argv[1], 'wb') as f:
                f.write(png(rows))
    out += resource(14, 1, group)
    with open(os.path.join(os.path.dirname(__file__), '..', 'crates', 'shell', 'icon.res'), 'wb') as f:
        f.write(out)


main()
