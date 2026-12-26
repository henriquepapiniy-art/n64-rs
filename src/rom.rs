//! Leitor de ROM de Nintendo 64.
//!
//! Formatos suportados (ordem de bytes):
//! - `.z64` (big-endian, nativo)
//! - `.v64` (bytes trocados dois a dois)
//! - `.n64` (palavras de 32 bits em little-endian)

use std::fmt;

const MAGIC_Z64: [u8; 4] = [0x80, 0x37, 0x12, 0x40];
const MAGIC_V64: [u8; 4] = [0x37, 0x80, 0x40, 0x12];
const MAGIC_N64: [u8; 4] = [0x40, 0x12, 0x37, 0x80];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ByteOrder {
    BigEndian,
    ByteSwapped,
    LittleEndianWords,
}

#[derive(Debug, PartialEq, Eq)]
pub enum RomError {
    TooSmall,
    UnknownFormat([u8; 4]),
}

impl fmt::Display for RomError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            RomError::TooSmall => write!(f, "arquivo menor que o cabeçalho da ROM"),
            RomError::UnknownFormat(m) => write!(f, "formato de ROM desconhecido: {:02X?}", m),
        }
    }
}

impl std::error::Error for RomError {}

/// Detecta a ordem de bytes pelos 4 primeiros bytes.
pub fn detect_byte_order(data: &[u8]) -> Result<ByteOrder, RomError> {
    if data.len() < 0x40 {
        return Err(RomError::TooSmall);
    }
    let magic: [u8; 4] = data[0..4].try_into().unwrap();
    match magic {
        MAGIC_Z64 => Ok(ByteOrder::BigEndian),
        MAGIC_V64 => Ok(ByteOrder::ByteSwapped),
        MAGIC_N64 => Ok(ByteOrder::LittleEndianWords),
        other => Err(RomError::UnknownFormat(other)),
    }
}

/// Converte qualquer formato suportado para big-endian (`.z64`).
pub fn to_big_endian(data: &[u8]) -> Result<Vec<u8>, RomError> {
    let order = detect_byte_order(data)?;
    let mut out = data.to_vec();
    match order {
        ByteOrder::BigEndian => {}
        ByteOrder::ByteSwapped => {
            for pair in out.chunks_exact_mut(2) {
                pair.swap(0, 1);
            }
        }
        ByteOrder::LittleEndianWords => {
            for word in out.chunks_exact_mut(4) {
                word.reverse();
            }
        }
    }
    Ok(out)
}

/// Campos principais do cabeçalho da ROM (sempre lidos já em big-endian).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Header {
    pub clock_rate: u32,
    pub entry_point: u32,
    pub crc1: u32,
    pub crc2: u32,
    pub title: String,
    pub game_code: String,
    pub country: char,
}

impl Header {
    /// Lê o cabeçalho de uma ROM já em big-endian.
    pub fn parse(z64: &[u8]) -> Result<Self, RomError> {
        if z64.len() < 0x40 {
            return Err(RomError::TooSmall);
        }
        let be32 = |off: usize| u32::from_be_bytes(z64[off..off + 4].try_into().unwrap());
        let title_bytes = &z64[0x20..0x34];
        let title = String::from_utf8_lossy(title_bytes)
            .trim_end_matches(|c: char| c == ' ' || c == '\0')
            .to_string();
        let game_code = String::from_utf8_lossy(&z64[0x3B..0x3F]).to_string();
        Ok(Header {
            clock_rate: be32(0x04),
            entry_point: be32(0x08),
            crc1: be32(0x10),
            crc2: be32(0x14),
            title,
            game_code,
            country: z64[0x3E] as char,
        })
    }
}

/// Uma ROM carregada, sempre armazenada em big-endian.
pub struct Rom {
    pub data: Vec<u8>,
    pub header: Header,
}

impl Rom {
    pub fn load(raw: &[u8]) -> Result<Self, RomError> {
        let data = to_big_endian(raw)?;
        let header = Header::parse(&data)?;
        Ok(Rom { data, header })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Monta uma ROM mínima de 0x40 bytes em big-endian.
    fn sample_z64() -> Vec<u8> {
        let mut rom = vec![0u8; 0x1000];
        rom[0..4].copy_from_slice(&MAGIC_Z64);
        rom[0x04..0x08].copy_from_slice(&0x0000_000Fu32.to_be_bytes());
        rom[0x08..0x0C].copy_from_slice(&0x8000_0400u32.to_be_bytes());
        rom[0x10..0x14].copy_from_slice(&0x1234_5678u32.to_be_bytes());
        rom[0x14..0x18].copy_from_slice(&0x9ABC_DEF0u32.to_be_bytes());
        rom[0x20..0x20 + 7].copy_from_slice(b"TESTROM");
        for b in &mut rom[0x27..0x34] {
            *b = b' ';
        }
        rom[0x3B..0x3F].copy_from_slice(b"NTSE");
        rom
    }

    #[test]
    fn detects_z64() {
        assert_eq!(detect_byte_order(&sample_z64()), Ok(ByteOrder::BigEndian));
    }

    #[test]
    fn v64_round_trips_to_z64() {
        let z64 = sample_z64();
        let mut v64 = z64.clone();
        for pair in v64.chunks_exact_mut(2) {
            pair.swap(0, 1);
        }
        assert_eq!(detect_byte_order(&v64), Ok(ByteOrder::ByteSwapped));
        assert_eq!(to_big_endian(&v64).unwrap(), z64);
    }

    #[test]
    fn n64_round_trips_to_z64() {
        let z64 = sample_z64();
        let mut n64 = z64.clone();
        for word in n64.chunks_exact_mut(4) {
            word.reverse();
        }
        assert_eq!(detect_byte_order(&n64), Ok(ByteOrder::LittleEndianWords));
        assert_eq!(to_big_endian(&n64).unwrap(), z64);
    }

    #[test]
    fn parses_header_fields() {
        let rom = Rom::load(&sample_z64()).unwrap();
        assert_eq!(rom.header.clock_rate, 0xF);
        assert_eq!(rom.header.entry_point, 0x8000_0400);
        assert_eq!(rom.header.crc1, 0x1234_5678);
        assert_eq!(rom.header.crc2, 0x9ABC_DEF0);
        assert_eq!(rom.header.title, "TESTROM");
        assert_eq!(rom.header.game_code, "NTSE");
        assert_eq!(rom.header.country, 'E');
    }

    #[test]
    fn rejects_unknown_and_small_files() {
        assert_eq!(detect_byte_order(&[0u8; 8]), Err(RomError::TooSmall));
        let mut junk = vec![0u8; 0x100];
        junk[0..4].copy_from_slice(&[1, 2, 3, 4]);
        assert_eq!(
            detect_byte_order(&junk),
            Err(RomError::UnknownFormat([1, 2, 3, 4]))
        );
    }
}
