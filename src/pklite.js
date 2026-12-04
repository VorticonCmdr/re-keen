// PKLite 1.x "large" executable unpacker. Browser-independent.
// Bits arrive in little-endian 16-bit words, least significant bit first; the
// next word is fetched as soon as the 16th bit is consumed, and literal bytes
// are interleaved in the same sequential stream.
const LENGTH_CODES = ['10','11','000','0010','0011','0100','01010','01011','01100','011010','011011','011100','0111010','0111011','0111100','01111010','01111011','01111100','011111010','011111011','011111100','011111101','011111110','011111111'];
const LENGTH_VALUES = [2,3,4,5,6,7,8,9,10,11,12,-1,13,14,15,16,17,18,19,20,21,22,23,24];
const OFFSET_CODES = ['1','0000','0001','00100','00101','00110','00111','010000','010001','010010','010011','010100','010101','010110','0101110','0101111','0110000','0110001','0110010','0110011','0110100','0110101','0110110','0110111','0111000','0111001','0111010','0111011','0111100','0111101','0111110','0111111'];
function tree(codes, values) {
  const root = {};
  codes.forEach((code, index) => {
    let node = root;
    for (const bit of code) node = node[bit] ||= {};
    node.value = values ? values[index] : index;
  });
  return root;
}
const LENGTHS = tree(LENGTH_CODES, LENGTH_VALUES), OFFSETS = tree(OFFSET_CODES);
function check(condition, message) { if (!condition) throw new Error(message); }

export function readMZ(bytes) {
  check(bytes.length >= 0x40 && bytes[0] === 0x4D && bytes[1] === 0x5A, 'Not a DOS MZ executable');
  const data = new DataView(bytes.buffer, bytes.byteOffset, bytes.byteLength), u16 = offset => data.getUint16(offset, true);
  const pages = u16(4), last = u16(2), headerSize = u16(8) * 16;
  const fileSize = Math.min(bytes.length, last ? (pages - 1) * 512 + last : pages * 512);
  const packer = String.fromCharCode(...bytes.subarray(0x1E, 0x24)) === 'PKLITE' ? 'PKLite' : null;
  return {
    headerSize, fileSize, relocations: u16(6), minAlloc: u16(0x0A), ss: u16(0x0E), sp: u16(0x10), ip: u16(0x14), cs: u16(0x16),
    packer, version: packer ? `${bytes[0x1D] & 15}.${String(bytes[0x1C]).padStart(2, '0')}` : null,
    large: packer ? !!(bytes[0x1D] & 0x20) : false, extra: packer ? !!(bytes[0x1D] & 0x10) : false,
  };
}

// Returns the unpacked load image (the bytes DOS would place after the PSP).
export function unpackPKLite(bytes) {
  const mz = readMZ(bytes);
  check(mz.packer === 'PKLite', 'Executable is not PKLite packed');
  check(mz.large && !mz.extra, 'Only PKLite large, non-encrypted packing is supported');
  // The stub stores its own paragraph count at 0x4E; packed data follows it.
  const start = mz.headerSize + (bytes[mz.headerSize + 0x4E] - 0x10) * 16;
  check(start > mz.headerSize && start < mz.fileSize, 'Cannot locate PKLite data');
  const output = new Uint8Array(1 << 20);
  let input = start, written = 0, word = 0, bits = 0;
  const byte = () => { check(input < mz.fileSize, 'Truncated PKLite stream'); return bytes[input++]; };
  const refill = () => { word = byte(); word |= byte() << 8; bits = 0; };
  const bit = () => { const value = word >> bits & 1; if (++bits === 16) refill(); return value; };
  const decode = root => { let node = root; while (node.value === undefined) { node = node[bit()]; check(node, 'Invalid PKLite code'); } return node.value; };
  refill();
  for (;;) {
    if (!bit()) { check(written < output.length, 'PKLite output too large'); output[written++] = byte(); continue; }
    let count = decode(LENGTHS);
    if (count < 0) {
      const extended = byte();
      if (extended === 0xFE) continue; // segment boundary marker
      if (extended === 0xFF) break;
      count = extended + 25;
    }
    const offset = (count === 2 ? 0 : decode(OFFSETS)) << 8 | byte();
    check(offset > 0 && offset <= written && written + count <= output.length, 'Invalid PKLite back-reference');
    for (let i = 0; i < count; i++, written++) output[written] = output[written - offset];
  }
  return { image: output.slice(0, written), mz, packedStart: start, packedEnd: input };
}
