"""Read and validate the selected hongkong vendor_boot before building."""

from dataclasses import dataclass
import hashlib
from pathlib import Path
import re
import struct
import tomllib

ROOT = Path(__file__).resolve().parents[1]
PARTITION_SIZE = 128 << 20
BLK = 8 << 20
PAGE = 4096
FOOTER_LEN, HEADER_LEN, TAG_HASH = 64, 256, 2
AL = lambda n: (n + PAGE - 1) // PAGE * PAGE


def parse(d):
    """Parse a newc cpio archive into [header, name, body] entries."""
    i, out = 0, []
    while i + 110 <= len(d) and d[i:i + 6] == b"070701":
        f = lambda o: int(d[i + o:i + o + 8], 16)
        h = dict(
            ino=f(6), mode=f(14), uid=f(22), gid=f(30), nlink=f(38), mtime=f(46),
            size=f(54), devmaj=f(62), devmin=f(70), rdevmaj=f(78), rdevmin=f(86),
            namesize=f(94), check=f(102),
        )
        s = i + 110 + h["namesize"]
        if h["namesize"] < 2 or s > len(d) or d[s - 1] or b"\0" in d[i + 110:s - 1]:
            raise ValueError("invalid recovery cpio name")
        name = d[i + 110:s - 1]
        s += (4 - s % 4) % 4
        if s + h["size"] > len(d):
            raise ValueError("truncated recovery cpio entry")
        body = d[s:s + h["size"]]
        i = s + h["size"]
        i += (4 - i % 4) % 4
        out.append([h, name, body])
        if name == b"TRAILER!!!":
            if body or any(d[i:]):
                raise ValueError("unexpected data after recovery cpio trailer")
            return out
    raise ValueError("incomplete stock recovery cpio archive")


def unframe(d):
    try:
        import lz4.block
    except ImportError:
        raise ValueError("Missing Python lz4. See the Python setup step in README.md.")
    if d[:4] != b"\x02\x21\x4c\x18":
        raise ValueError("the recovery ramdisk is not LZ4 legacy framed")
    p, parts, total = 4, [], 0
    while p + 4 <= len(d):
        n = struct.unpack("<I", d[p:p + 4])[0]
        p += 4
        if n == 0:
            break
        if p + n > len(d):
            raise ValueError("truncated recovery LZ4 block")
        try:
            block = lz4.block.decompress(d[p:p + n], uncompressed_size=BLK)
        except lz4.block.LZ4BlockError as error:
            raise ValueError("damaged LZ4 recovery block") from error
        total += len(block)
        if total > 256 << 20:
            raise ValueError("recovery ramdisk too large")
        parts.append(block)
        p += n
    if p != len(d):
        raise ValueError("invalid recovery LZ4 length")
    return b"".join(parts)


def stock_device(props):
    keys = {b"ro.product.vendor.device", b"ro.product.odm.device",
            b"ro.product.system.device", b"ro.product.device", b"ro.product.product.device",
            b"ro.product.system_ext.device"}
    devices = set()
    for line in props.splitlines():
        key, _, value = line.partition(b"=")
        if key.strip() in keys and value.strip():
            devices.add(value.strip())
    if len(devices) != 1:
        raise ValueError("missing or conflicting device names in stock prop.default")
    device = devices.pop()
    if device != b"hongkong":
        raise ValueError("unsupported stock device: %r" % device)
    return device.decode("ascii")


def stock_metadata(img):
    """Keep the unsigned AVB layout, salt and build properties used by the official base."""
    footer = img[-FOOTER_LEN:]
    if footer[:4] != b"AVBf":
        raise ValueError("missing vendor_boot footer")
    if struct.unpack_from(">II", footer, 4) != (1, 0) or any(footer[36:]):
        raise ValueError("unsupported AVB footer version or reserved data")
    body, offset, length = struct.unpack_from(">QQQ", footer, 12)
    if body != offset or length < HEADER_LEN or offset + length > len(img) - PAGE:
        raise ValueError("invalid stock AVB offsets")
    vb = bytearray(img[offset:offset + length])
    auth, aux, alg = struct.unpack_from(">QQI", vb, 12)
    if vb[:4] != b"AVB0" or auth or alg or HEADER_LEN + aux != length:
        raise ValueError("unsupported AVB layout, refusing to modify the image")
    rel, size = struct.unpack_from(">QQ", vb, 96)
    at = HEADER_LEN + rel
    end = at + size
    if end > len(vb):
        raise ValueError("invalid AVB descriptor area")
    found = None
    while at < end:
        if end - at < 16:
            raise ValueError("truncated AVB descriptor")
        tag, rest = struct.unpack_from(">QQ", vb, at)
        stop = at + 16 + rest
        if stop > end or rest % 8:
            raise ValueError("invalid AVB descriptor length")
        if tag == TAG_HASH:
            if found is not None or rest < 116:
                raise ValueError("invalid vendor_boot hash descriptor")
            n, algo, ns, ss, ds = struct.unpack_from(">Q32sIII", vb, at + 16)
            name = at + 132
            digest = name + ns + ss
            if (n != body or algo.rstrip(b"\0") != b"sha256" or ds != 32 or digest + ds > stop
                    or vb[name:name + ns] != b"vendor_boot"):
                raise ValueError("unexpected vendor_boot hash descriptor")
            salt = bytes(vb[name + ns:digest])
            check = hashlib.sha256(salt)
            check.update(memoryview(img)[:body])
            if check.digest() != vb[digest:digest + ds]:
                raise ValueError("vendor_boot hash does not match its descriptor")
            found = (at + 16, digest, salt)
        elif tag != 0:
            raise ValueError("unexpected AVB descriptor in stock image")
        at = stop
    if not found:
        raise ValueError("missing vendor_boot hash descriptor")
    return vb, found


def build_id(props):
    # The recovery's incremental ID can be shorter than the OTA filename.
    for line in props.splitlines():
        key, _, value = line.partition(b"=")
        if key.strip() == b"ro.build.version.incremental" and re.fullmatch(
            rb"[A-Za-z0-9][A-Za-z0-9_.-]{0,79}", value.strip()
        ):
            return value.strip().decode("ascii")
    return "unknown"


def check_original(names, props):
    if any(n == "skyward" or n.startswith("skyward/") for n in names) or "system/etc/init/skyward-mtp.rc" in names:
        raise ValueError("already packed with Skyward, use the original vendor_boot.img")
    for name in ("system/bin/recovery", "prop.default", "system/bin/update_engine_sideload"):
        if name not in names:
            raise ValueError("stock recovery is missing " + name)
    return stock_device(props)


@dataclass
class Stock:
    header: bytes
    dtb: bytes
    table: bytes
    bootconfig: bytes
    frames: list[bytes]
    recovery: int
    entries: list
    vbmeta: bytearray
    hash_fields: tuple
    config: bytes
    version: str
    sha256: str

    def report(self):
        print(f"Stock OK: hongkong | {self.version} | {len(self.frames)} fragments")
        print("Stock SHA-256:", self.sha256)

    @property
    def output_name(self):
        return f"Skyward-hongkong-{self.version}-{self.sha256[:12]}-vendor_boot.img"


def read_stock(path, config=None):
    if not path.is_file():
        raise ValueError(f"missing stock vendor_boot: {path}")
    if path.stat().st_size != PARTITION_SIZE:
        raise ValueError("expected a 128 MiB vendor_boot.img (134217728 bytes)")
    img = path.read_bytes()
    if len(img) != PARTITION_SIZE or img[:8] != b"VNDRBOOT":
        raise ValueError(f"{path} is not a vendor_boot image")
    if struct.unpack_from("<II", img, 8) != (4, PAGE):
        raise ValueError("expected vendor_boot v4 with 4096-byte pages")

    rsize, = struct.unpack_from("<I", img, 24)
    hsize, dsize = struct.unpack_from("<II", img, 2096)
    tsize, count, step, bcfg = struct.unpack_from("<IIII", img, 2112)
    if hsize != 2128 or step != 108 or not count or tsize != count * step:
        raise ValueError("unsupported vendor_boot header or ramdisk table")
    d = PAGE + AL(rsize)
    t = d + AL(dsize)
    b = t + AL(tsize)
    body, offset, length = struct.unpack_from(">QQQ", img, len(img) - 52)
    if body != AL(b + bcfg) or offset != body or offset + length > len(img) - PAGE:
        raise ValueError("invalid vendor_boot layout or AVB length")
    vbmeta, fields = stock_metadata(img)
    # Rebuilding moves these sections. Do not silently discard unknown data.
    for lo, hi in ((hsize, PAGE), (PAGE + rsize, d), (d + dsize, t), (t + tsize, b),
                   (b + bcfg, body), (offset + length, len(img) - FOOTER_LEN)):
        if img.count(b"\0", lo, hi) != hi - lo:
            raise ValueError("unexpected data in vendor_boot padding")

    frames, cursor, recovery = [], 0, None
    for i in range(count):
        size, start, kind = struct.unpack_from("<III", img, t + i * step)
        if start != cursor or not size or start + size > rsize:
            raise ValueError("invalid or overlapping ramdisk fragments")
        cursor += size
        frames.append(img[PAGE + start:PAGE + cursor])
        if kind == 2:
            if recovery is not None:
                raise ValueError("multiple recovery fragments")
            recovery = i
    if cursor != rsize or recovery is None:
        raise ValueError("incomplete ramdisk table or no recovery fragment")

    entries = parse(unframe(frames[recovery]))
    files = {name.decode("utf-8"): (header, data) for header, name, data in entries}
    if len(files) != len(entries):
        raise ValueError("duplicate recovery cpio entries")
    props = files.get("prop.default", (None, b""))[1]
    device = check_original(files, props)
    config = config or ROOT / "devices" / (device + ".toml")
    cfg = config.read_bytes()
    profile = tomllib.loads(cfg.decode("utf-8"))
    if profile["device"]["codename"] != device:
        raise ValueError("stock device does not match " + str(config))
    if "update" in profile:
        server = profile["update"]["server"]
        if "wlan" not in profile or not isinstance(server, str) or not server.startswith("https://"):
            raise ValueError("online updates need WLAN and an HTTPS update server")

    version = build_id(props)
    digest = hashlib.sha256(img).hexdigest()
    if "image_base" in profile:
        raise ValueError("remove the obsolete [image_base] section from the device profile")
    cfg = cfg.rstrip() + (
        f'\n\n[image_base]\npartition = "vendor_boot"\nversion = "{version}"\nsha256 = "{digest}"\n'
    ).encode("ascii")
    return Stock(img[:hsize], img[d:d + dsize], img[t:t + tsize], img[b:b + bcfg],
                 frames, recovery, entries, vbmeta, fields, cfg, version, digest)
