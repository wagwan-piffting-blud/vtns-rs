//! Decoder for `merged-*.dat` unit payloads: headerless mono Shorten streams
//! (vt_eng.dll `wav_ShortenDecode` 0x10001b30). Bit-exact to the engine.

const FN_QUIT: u32 = 4;
const FN_BLOCKSIZE: u32 = 5;
const FN_BITSHIFT: u32 = 6;
const FN_ZERO: u32 = 8;

struct BitReader<'a> {
    data: &'a [u8],
    pos: usize,
    word: u64,
    nbits: u32,
}

impl<'a> BitReader<'a> {
    #[inline]
    fn new(data: &'a [u8]) -> Self {
        BitReader { data, pos: 0, word: 0, nbits: 0 }
    }

    #[cold]
    #[inline(never)]
    fn refill32_tail(&mut self) -> u32 {
        let mut w = [0u8; 4];
        let rem = self.data.len().saturating_sub(self.pos);
        if rem > 0 {
            w[..rem].copy_from_slice(&self.data[self.pos..self.pos + rem]);
        }
        u32::from_be_bytes(w)
    }

    #[inline(always)]
    fn refill32(&mut self) {
        // Past the payload the engine reads its zero-filled staging window.
        let w = if self.pos + 4 <= self.data.len() {
            let d = &self.data[self.pos..self.pos + 4];
            u32::from_be_bytes([d[0], d[1], d[2], d[3]])
        } else {
            self.refill32_tail()
        };
        self.word |= (w as u64) << (32 - self.nbits);
        self.nbits += 32;
        self.pos += 4;
    }

    #[inline(always)]
    fn overrun(&self) -> bool {
        let eff_pos = if self.nbits > 32 { self.pos - 4 } else { self.pos };
        eff_pos > self.data.len() + 64
    }

    #[cold]
    fn uvar_slow(&mut self, mut n: u32) -> Option<u32> {
        let mut v: u32 = 0;
        loop {
            if self.nbits == 0 {
                self.refill32();
            }
            let lz = self.word.leading_zeros();
            if lz < self.nbits {
                let consume = lz + 1;
                self.word <<= consume;
                self.nbits -= consume;
                v = v.wrapping_add(lz);
                break;
            }
            v = v.wrapping_add(self.nbits);
            self.word = 0;
            self.nbits = 0;
            self.refill32();
            if self.overrun() {
                return None;
            }
        }
        while n > 0 {
            if self.nbits == 0 {
                self.refill32();
            }
            let take = n.min(self.nbits).min(32);
            let lo = (self.word >> (64 - take)) as u32;
            self.word <<= take;
            self.nbits -= take;
            v = v.wrapping_shl(take) | lo;
            n -= take;
        }
        Some(v)
    }

    #[inline(always)]
    fn uvar(&mut self, n: u32) -> Option<u32> {
        if self.nbits < 32 {
            self.refill32();
        }
        let lz = self.word.leading_zeros();
        let need = (lz as u64) + 1 + (n as u64);
        if need <= self.nbits as u64 && n <= 32 {
            let after_unary = self.word << (lz + 1);
            let lo = if n == 0 { 0 } else { (after_unary >> (64 - n)) as u32 };
            self.word <<= need as u32;
            self.nbits -= need as u32;
            return Some(lz.wrapping_shl(n) | lo);
        }
        self.uvar_slow(n)
    }

    #[inline(always)]
    fn uvar_nz(&mut self, n: u32) -> Option<u32> {
        if self.nbits < 32 {
            self.refill32();
        }
        let lz = self.word.leading_zeros();
        let need = (lz as u64) + 1 + (n as u64);
        if need <= self.nbits as u64 {
            let lo = ((self.word << (lz + 1)) >> (64 - n)) as u32;
            self.word <<= need as u32;
            self.nbits -= need as u32;
            return Some((lz << n) | lo);
        }
        self.uvar_slow(n)
    }

    #[inline(always)]
    fn svar(&mut self, n: u32) -> Option<i32> {
        let u = if n < 31 { self.uvar_nz(n + 1)? } else { self.uvar(n + 1)? };
        Some(if u & 1 != 0 { !(u >> 1) as i32 } else { (u >> 1) as i32 })
    }
}

#[inline(always)]
fn to_s16(v: i32) -> i16 {
    v.min(0x7fff) as u16 as i16
}

#[derive(Debug, PartialEq, Eq)]
pub enum DecodeError {
    Truncated,
    UnsupportedCommand(u32),
}

/// Decode one unit payload into 16-bit samples, appending to `out`.
pub fn decode_into(coded: &[u8], out: &mut Vec<i16>) -> Result<(), DecodeError> {
    let mut br = BitReader::new(coded);
    let mut blocksize: u32 = 256;
    let mut bitshift: u32 = 0;
    let mut means = [0i32; 4];
    let (mut h3, mut h2, mut h1) = (0i32, 0i32, 0i32);
    let mut stack_blk = [0i32; 256];
    let mut heap_blk: Vec<i32> = Vec::new();

    let mut cmd = br.uvar(2).ok_or(DecodeError::Truncated)?;
    while cmd != FN_QUIT {
        match cmd {
            0..=3 | FN_ZERO => {
                let bs = blocksize as usize;
                let blk: &mut [i32] = if bs <= stack_blk.len() {
                    &mut stack_blk[..bs]
                } else {
                    heap_blk.resize(bs, 0);
                    &mut heap_blk[..bs]
                };
                let mut sum: i64 = 0;
                if cmd == FN_ZERO {
                    blk.fill(0);
                } else {
                    let energy = br.uvar(3).ok_or(DecodeError::Truncated)?;
                    match cmd {
                        0 => {
                            let msum: i64 = means.iter().map(|&m| m as i64).sum();
                            let mut coffset = ((2 + msum) / 4) as i32;
                            if bitshift > 0 {
                                coffset = (coffset >> (bitshift - 1)) >> 1;
                            }
                            let c64 = coffset as i64;
                            for slot in blk.iter_mut() {
                                let v = (br.svar(energy).ok_or(DecodeError::Truncated)? as i64 + c64) as u32 as i32;
                                *slot = v;
                                sum += v as i64;
                            }
                        }
                        1 => {
                            for slot in blk.iter_mut() {
                                let v = (br.svar(energy).ok_or(DecodeError::Truncated)? as i64 + h1 as i64) as u32 as i32;
                                *slot = v;
                                sum += v as i64;
                                h3 = h2;
                                h2 = h1;
                                h1 = v;
                            }
                        }
                        2 => {
                            for slot in blk.iter_mut() {
                                let v = (br.svar(energy).ok_or(DecodeError::Truncated)? as i64 + 2 * h1 as i64 - h2 as i64)
                                    as u32 as i32;
                                *slot = v;
                                sum += v as i64;
                                h3 = h2;
                                h2 = h1;
                                h1 = v;
                            }
                        }
                        3 => {
                            for slot in blk.iter_mut() {
                                let v = (br.svar(energy).ok_or(DecodeError::Truncated)? as i64
                                    + 3 * (h1 as i64 - h2 as i64)
                                    + h3 as i64) as u32 as i32;
                                *slot = v;
                                sum += v as i64;
                                h3 = h2;
                                h2 = h1;
                                h1 = v;
                            }
                        }
                        _ => unreachable!(),
                    }
                }
                if bs > 0 {
                    let acc = ((blocksize / 2) as i64 + sum) as u32 as i32;
                    means.rotate_left(1);
                    means[3] = ((acc / blocksize as i32) as u32).wrapping_shl(bitshift) as i32;
                    if cmd == 0 || cmd == FN_ZERO {
                        match bs {
                            1 => {
                                h3 = h2;
                                h2 = h1;
                                h1 = blk[0];
                            }
                            2 => {
                                h3 = h1;
                                h2 = blk[0];
                                h1 = blk[1];
                            }
                            _ => {
                                h3 = blk[bs - 3];
                                h2 = blk[bs - 2];
                                h1 = blk[bs - 1];
                            }
                        }
                    }
                }
                out.reserve(bs);
                if bitshift > 0 {
                    for &v in blk.iter() {
                        out.push(to_s16((v as u32).wrapping_shl(bitshift) as i32));
                    }
                } else {
                    for &v in blk.iter() {
                        out.push(to_s16(v));
                    }
                }
            }
            FN_BLOCKSIZE => {
                let bits = br.uvar(2).ok_or(DecodeError::Truncated)?;
                blocksize = br.uvar(bits).ok_or(DecodeError::Truncated)?;
                if blocksize > 1 << 20 {
                    return Err(DecodeError::Truncated);
                }
            }
            FN_BITSHIFT => bitshift = br.uvar(2).ok_or(DecodeError::Truncated)?,
            other => return Err(DecodeError::UnsupportedCommand(other)),
        }
        if br.overrun() {
            return Err(DecodeError::Truncated);
        }
        cmd = br.uvar(2).ok_or(DecodeError::Truncated)?;
    }
    Ok(())
}

pub fn decode(coded: &[u8]) -> Result<Vec<i16>, DecodeError> {
    let mut out = Vec::new();
    decode_into(coded, &mut out)?;
    Ok(out)
}
