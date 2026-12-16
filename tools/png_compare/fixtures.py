"""Make a small, deterministic PNG matrix and independent byte expectations."""
from __future__ import annotations

import struct
import zlib

SIGNATURE = bytes.fromhex("89504e470d0a1a0a")
ADAM7 = [(0,0,8,8), (4,0,8,8), (0,4,4,8), (2,0,4,4), (0,2,2,4), (1,0,2,2), (0,1,1,2)]
CHANNELS = {0: 1, 2: 3, 3: 1, 4: 2, 6: 4}
PALETTE = [(34, 66, 183, 0), (151, 76, 5, 80), (19, 243, 47, 255), (72, 20, 175, 255)]
FORMATS = (
    ("rgba-one",1,1,6,8,False), ("rgba-rows",5,7,6,8,False),
    ("rgba-adam7",9,6,6,8,True), ("rgba-16",5,7,6,16,False),
    ("rgb-8-key",5,7,2,8,False), ("rgb-16-key",5,7,2,16,True),
    ("gray-1",9,6,0,1,True), ("gray-2-key",5,7,0,2,False),
    ("gray-4",5,7,0,4,False), ("gray-8",5,7,0,8,False),
    ("gray-16",5,7,0,16,True), ("gray-alpha-8",5,7,4,8,False),
    ("gray-alpha-16",5,7,4,16,True), ("palette-1",9,6,3,1,True),
    ("palette-2",5,7,3,2,False), ("palette-4",5,7,3,4,True),
    ("palette-8",5,7,3,8,False),
)


def chunk(kind, data):
    return struct.pack(">I", len(data)) + kind + data + struct.pack(">I", zlib.crc32(kind + data))


def paeth(a, b, c):
    estimate = a + b - c
    return min((a, b, c), key=lambda value: abs(value - estimate))


def raw_bytes(samples, depth):
    if depth == 16:
        return struct.pack(">" + "H" * len(samples), *samples)
    if depth == 8:
        return bytes(samples)
    packed = bytearray((len(samples)*depth + 7)//8)
    for i, sample in enumerate(samples):
        packed[i*depth//8] |= sample << (8 - depth - (i*depth)%8)
    return bytes(packed)


def encode(w, h, color, depth, interlace, pixels, palette=b"", transparency=b""):
    stride = max(1, CHANNELS[color] * depth // 8)
    out = bytearray()
    for index, (left, top, dx, dy) in enumerate(ADAM7 if interlace else [(0,0,1,1)]):
        if left >= w or top >= h:
            continue
        previous = bytes()
        for y in range(top, h, dy):
            row = raw_bytes([c for x in range(left,w,dx) for c in pixels[y*w+x]], depth)
            last = previous or bytes(len(row))
            method = (index+y) % 5
            out.append(method)
            for i, now in enumerate(row):
                a = row[i-stride] if i >= stride else 0
                b = last[i]
                c = last[i-stride] if i >= stride else 0
                out.append((now-(0,a,b,(a+b)//2,paeth(a,b,c))[method]) % 256)
            previous = row
    header = struct.pack(">IIBBBBB",w,h,depth,color,0,0,int(interlace))
    compressed = zlib.compress(out)
    split = len(compressed)//2
    return (SIGNATURE + chunk(b"IHDR", header) + (chunk(b"PLTE",palette) if palette else b"")
            + (chunk(b"tRNS",transparency) if transparency else b"")
            + chunk(b"IDAT",compressed[:split]) + chunk(b"IDAT",compressed[split:]) + chunk(b"IEND",b""))


def pad(w, h, rgba):
    width, height = (w+3)//4*4, (h+3)//4*4
    rows = [rgba[y*w*4:(y+1)*w*4] + bytes((width-w)*4) for y in range(h)]
    return width, height, b"".join(rows) + bytes(width*(height-h)*4)


def tiles(w, h, rgba):
    width,height,padded = pad(w,h,rgba)
    result = bytearray(width*height*4)
    for y in range(height):
        for x in range(width):
            pixel = (y*width+x)*4
            base = ((y//4)*(width//4) + x//4)*64 + ((y%4)*4 + x%4)*2
            red,green,blue,alpha = padded[pixel:pixel+4]
            result[base:base+2] = bytes((alpha,red))
            result[base+32:base+34] = bytes((green,blue))
    return bytes(result)


def scenes():
    for name,w,h,color,depth,interlace in FORMATS:
        maximum = (1<<depth)-1
        pixels=[]
        palette=alpha=b""
        if color==3:
            table=PALETTE[:min(4,maximum+1)]
            palette=bytes(c for pixel in table for c in pixel[:3])
            alpha=bytes(pixel[3] for pixel in table[:2])
        key=None
        if name.endswith("key"):
            key = (maximum//3,)*(1 if color==0 else 3)
            alpha = struct.pack(">"+"H"*len(key),*key)
        raw=bytearray()
        for y in range(h):
            for x in range(w):
                if color==3:
                    value=(x+3*y)%len(table)
                    samples=(value,)
                    rgba=table[value]
                else:
                    samples=tuple((17+971*x+1439*y+10871*i)%(maximum+1) for i in range(CHANNELS[color]))
                    if key and (x+y)%4==0:
                        samples=key
                    byte=lambda v: (v>>8) if depth==16 else (v*255)//maximum
                    transparency = 0 if samples == key else 255
                    if color==0:
                        rgba=(byte(samples[0]),)*3+(transparency,)
                    elif color==2:
                        rgba=tuple(map(byte,samples))+(transparency,)
                    elif color==4:
                        rgba=(byte(samples[0]),)*3+(byte(samples[1]),)
                    else:
                        rgba=tuple(map(byte,samples))
                pixels.append(samples)
                raw.extend(rgba)
        yield name,w,h,encode(w,h,color,depth,interlace,pixels,palette,alpha),bytes(raw),tiles(w,h,raw)


def fixture_bytes():
    return b"HIMG\x01" + b"".join(struct.pack(">BBH",w,h,len(png))+png+raw+gx
                                for _,w,h,png,raw,gx in scenes())


def truecolor_icons():
    """The same ordinary RGB raster, with and without an explicit color key."""
    width, height = 128, 48
    samples = [(x, 5*y, x ^ y) for y in range(height) for x in range(width)]
    for name, key in (("rgb", None), ("rgb-key-adam7", (17,115,6))):
        alpha = struct.pack(">HHH",*key) if key else b""
        png = encode(width,height,2,8,bool(key),samples,transparency=alpha)
        raw = bytes(c for pixel in samples for c in (*pixel, 0 if pixel == key else 255))
        yield name, png, tiles(width,height,raw)
