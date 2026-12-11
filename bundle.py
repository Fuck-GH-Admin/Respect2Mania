"""Random-access UnityFS reads. Keep only a few decompressed blocks in memory."""

from bisect import bisect_right
from functools import lru_cache
from io import BytesIO, RawIOBase
from struct import calcsize, unpack

import lz4.block
from UnityPy.files.File import File
from UnityPy.files.SerializedFile import SerializedFile
from UnityPy.streams import EndianBinaryReader


def read_exact(stream, size):
    data = stream.read(size)
    if len(data) != size:
        raise ValueError("资源包数据提前结束。")
    return data


def number(stream, fmt):
    return unpack(">" + fmt, read_exact(stream, calcsize(">" + fmt)))


def cstring(stream):
    chars = bytearray()
    for _ in range(1024):
        char = read_exact(stream, 1)
        if char == b"\0":
            return chars.decode("utf-8")
        chars.extend(char)
    raise ValueError("资源包文件名过长。")


def unpack_block(data, expected, flags):
    mode = flags & 0x3F
    if mode == 0 and len(data) == expected:
        return data
    if mode in (2, 3):
        decoded = lz4.block.decompress(data, uncompressed_size=expected)
        if len(decoded) == expected:
            return decoded
        raise ValueError("资源包的解压长度与目录记录不符。")
    raise ValueError(f"资源包使用了暂不支持的压缩格式 {mode}。")


class Archive:
    def __init__(self, path):
        self.path = path
        self.stream = path.open("rb")
        self._read_block = lru_cache(maxsize=32)(self._read_block)
        try:
            self._read_directory()
        except Exception:
            self.close()
            raise

    def _read_directory(self):
        stream = self.stream
        signature = cstring(stream)
        version, = number(stream, "I")
        if signature != "UnityFS" or version not in (7, 8):
            raise ValueError(f"{self.path.name} 使用了暂不支持的 UnityFS 包头。")
        cstring(stream)
        cstring(stream)
        archive_size, encoded, decoded, flags = number(stream, "QIII")
        if archive_size != self.path.stat().st_size or not (16 <= decoded <= 8_388_608):
            raise ValueError(f"{self.path.name} 的包头大小不正确。")
        first = (stream.tell() + 15) & ~15
        info_start = archive_size - encoded if flags & 0x80 else first
        stream.seek(info_start)
        info = BytesIO(unpack_block(read_exact(stream, encoded), decoded, flags))
        info.seek(16)
        nblocks, = number(info, "I")
        if nblocks > (decoded - 24) // 10:
            raise ValueError("资源包的分块数量不正确。")
        data_start = first if flags & 0x80 else stream.tell()
        if flags & 0x200:
            data_start = (data_start + 15) & ~15
        self.starts = []
        self.blocks = []
        self.length = 0
        for _ in range(nblocks):
            size, packed, codec = number(info, "IIH")
            if not 0 < size <= 16_777_216 or not packed:
                raise ValueError("资源包的分块大小不正确。")
            self.starts.append(self.length)
            self.blocks.append((data_start, packed, size, codec))
            self.length += size
            data_start += packed
        if data_start > (info_start if flags & 0x80 else archive_size):
            raise ValueError("资源包的分块超出文件范围。")
        entries, = number(info, "I")
        if entries > (decoded - info.tell()) // 21:
            raise ValueError("资源包内部目录损坏。")
        self.entries = []
        for _ in range(entries):
            offset, size, kind = number(info, "QQI")
            name = cstring(info)
            if offset + size > self.length:
                raise ValueError("资源包内部文件超出数据范围。")
            self.entries.append((name, offset, size, kind))

    def _read_block(self, index):
        offset, encoded, size, flags = self.blocks[index]
        self.stream.seek(offset)
        return unpack_block(read_exact(self.stream, encoded), size, flags)

    def read(self, offset, size):
        data = bytearray()
        while size > 0:
            index = bisect_right(self.starts, offset) - 1
            chunk = self._read_block(index)
            start = offset - self.starts[index]
            take = min(size, len(chunk) - start)
            data.extend(chunk[start:start + take])
            offset += take
            size -= take
        return bytes(data)

    def attach(self, env):
        bundle = File(parent=env, name=self.path.name)
        env.files[self.path.name] = bundle
        for name, offset, size, flags in self.entries:
            reader = EndianBinaryReader(ArchiveSlice(self, offset, size))
            entry = SerializedFile(reader, bundle, name) if flags & 4 else reader
            bundle.files[name] = entry
            env.register_cab(name, entry)
        return tuple(entry for entry in bundle.files.values() if isinstance(entry, SerializedFile))

    def close(self):
        self.release_blocks()
        self.stream.close()

    def release_blocks(self):
        self._read_block.cache_clear()


class ArchiveSlice(RawIOBase):
    def __init__(self, archive, start, length):
        self.archive = archive
        self.start = start
        self.length = length
        self.position = 0

    def seek(self, offset, whence=0):
        base = (0, self.position, self.length)[whence]
        if offset + base < 0:
            raise ValueError("资源包读取位置为负数。")
        self.position = offset + base
        return self.position

    def tell(self):
        return self.position

    def read(self, size=-1):
        available = max(0, self.length - self.position)
        count = available if size is None or size < 0 else min(size, available)
        data = self.archive.read(self.start + self.position, count)
        self.position += count
        return data
