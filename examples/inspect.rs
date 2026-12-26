use n64_rs::rom::{detect_byte_order, Rom};

fn main() {
    let path = std::env::args().nth(1).expect("uso: inspect <arquivo.z64>");
    let raw = std::fs::read(&path).expect("não consegui ler o arquivo");
    println!("tamanho: {} bytes ({} MiB)", raw.len(), raw.len() / (1024 * 1024));
    println!("ordem de bytes: {:?}", detect_byte_order(&raw).expect("formato inválido"));
    let rom = Rom::load(&raw).expect("falha ao carregar a ROM");
    let h = &rom.header;
    println!("título: {:?}", h.title);
    println!("código: {:?}", h.game_code);
    println!("região: {:?}", h.country);
    println!("clock rate: 0x{:08X}", h.clock_rate);
    println!("entry point: 0x{:08X}", h.entry_point);
    println!("CRC1: 0x{:08X}", h.crc1);
    println!("CRC2: 0x{:08X}", h.crc2);
}
