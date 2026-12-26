//! CPU MIPS R4300i do Nintendo 64 (versão inicial).
//!
//! Esta primeira versão implementa um subconjunto de instruções suficiente
//! para testar busca, decodificação, execução, memória e delay slot de branch.
//! Ainda não há cache, exceções, TLB nem coprocessadores.

/// Memória física simplificada: RDRAM de 8 MiB em 0x0000_0000.
pub struct Bus {
    pub rdram: Vec<u8>,
}

pub const RDRAM_SIZE: usize = 8 * 1024 * 1024;

impl Bus {
    pub fn new() -> Self {
        Bus {
            rdram: vec![0; RDRAM_SIZE],
        }
    }

    /// Converte endereço virtual (KSEG0/KSEG1) para físico.
    fn phys(addr: u32) -> usize {
        (addr & 0x1FFF_FFFF) as usize
    }

    pub fn read32(&self, addr: u32) -> u32 {
        let p = Self::phys(addr);
        match self.rdram.get(p..p + 4) {
            Some(b) => u32::from_be_bytes(b.try_into().unwrap()),
            None => 0,
        }
    }

    pub fn write32(&mut self, addr: u32, value: u32) {
        let p = Self::phys(addr);
        if let Some(b) = self.rdram.get_mut(p..p + 4) {
            b.copy_from_slice(&value.to_be_bytes());
        }
    }

    /// Copia palavras de 32 bits (big-endian) para a memória a partir de `addr`.
    pub fn load_words(&mut self, addr: u32, words: &[u32]) {
        for (i, w) in words.iter().enumerate() {
            self.write32(addr.wrapping_add((i * 4) as u32), *w);
        }
    }
}

impl Default for Bus {
    fn default() -> Self {
        Self::new()
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum CpuError {
    UnimplementedInstruction { pc: u32, instr: u32 },
}

pub struct Cpu {
    pub gpr: [u64; 32],
    pub hi: u64,
    pub lo: u64,
    /// Endereço da instrução atual.
    pub pc: u32,
    /// Endereço da próxima instrução (usado para o delay slot de branches).
    pub next_pc: u32,
    pub bus: Bus,
}

/// Estende um valor de 32 bits com sinal para 64 bits.
fn sext32(v: u32) -> u64 {
    v as i32 as i64 as u64
}

impl Cpu {
    /// Cria a CPU com PC no início de KSEG0 (0x8000_0000), como após o boot.
    pub fn new(bus: Bus) -> Self {
        Cpu {
            gpr: [0; 32],
            hi: 0,
            lo: 0,
            pc: 0x8000_0000,
            next_pc: 0x8000_0004,
            bus,
        }
    }

    fn reg(&self, r: u32) -> u64 {
        self.gpr[r as usize]
    }

    fn set_reg(&mut self, r: u32, v: u64) {
        // $zero é sempre 0.
        if r != 0 {
            self.gpr[r as usize] = v;
        }
    }

    /// Executa uma instrução.
    pub fn step(&mut self) -> Result<(), CpuError> {
        let addr = self.pc;
        let instr = self.bus.read32(addr);

        // Avança o pipeline de dois estágios: a instrução em `next_pc` vira a atual.
        self.pc = self.next_pc;
        self.next_pc = self.next_pc.wrapping_add(4);

        self.execute(addr, instr)
    }

    /// Executa `n` instruções ou para no primeiro erro.
    pub fn run(&mut self, n: usize) -> Result<(), CpuError> {
        for _ in 0..n {
            self.step()?;
        }
        Ok(())
    }

    fn execute(&mut self, addr: u32, instr: u32) -> Result<(), CpuError> {
        let op = instr >> 26;
        let rs = (instr >> 21) & 31;
        let rt = (instr >> 16) & 31;
        let rd = (instr >> 11) & 31;
        let sa = (instr >> 6) & 31;
        let funct = instr & 0x3F;
        let imm = instr & 0xFFFF;
        let simm = imm as u16 as i16 as i32;
        let target = instr & 0x03FF_FFFF;

        match op {
            // SPECIAL
            0x00 => match funct {
                0x00 => {
                    // SLL (NOP quando rd = rt = 0 e sa = 0)
                    let v = (self.reg(rt) as u32) << sa;
                    self.set_reg(rd, sext32(v));
                }
                0x08 => {
                    // JR
                    self.next_pc = self.reg(rs) as u32;
                }
                0x2D => {
                    // DADDU
                    self.set_reg(rd, self.reg(rs).wrapping_add(self.reg(rt)));
                }
                0x21 => {
                    // ADDU
                    let v = (self.reg(rs) as u32).wrapping_add(self.reg(rt) as u32);
                    self.set_reg(rd, sext32(v));
                }
                0x25 => {
                    // OR
                    self.set_reg(rd, self.reg(rs) | self.reg(rt));
                }
                _ => return Err(CpuError::UnimplementedInstruction { pc: addr, instr }),
            },
            0x02 => {
                // J
                self.next_pc = (addr.wrapping_add(4) & 0xF000_0000) | (target << 2);
            }
            0x03 => {
                // JAL
                self.set_reg(31, sext32(addr.wrapping_add(8)));
                self.next_pc = (addr.wrapping_add(4) & 0xF000_0000) | (target << 2);
            }
            0x04 => {
                // BEQ
                if self.reg(rs) == self.reg(rt) {
                    self.next_pc = addr.wrapping_add(4).wrapping_add((simm << 2) as u32);
                }
            }
            0x05 => {
                // BNE
                if self.reg(rs) != self.reg(rt) {
                    self.next_pc = addr.wrapping_add(4).wrapping_add((simm << 2) as u32);
                }
            }
            0x18 => {
                // DADDI (sem exceção de overflow por enquanto)
                self.set_reg(rt, self.reg(rs).wrapping_add(simm as i64 as u64));
            }
            0x19 => {
                // DADDIU
                self.set_reg(rt, self.reg(rs).wrapping_add(simm as i64 as u64));
            }
            0x09 => {
                // ADDIU
                let v = (self.reg(rs) as u32).wrapping_add(simm as u32);
                self.set_reg(rt, sext32(v));
            }
            0x0D => {
                // ORI (imediato sem sinal)
                self.set_reg(rt, self.reg(rs) | imm as u64);
            }
            0x0F => {
                // LUI
                self.set_reg(rt, sext32(imm << 16));
            }
            0x23 => {
                // LW
                let a = (self.reg(rs) as u32).wrapping_add(simm as u32);
                let v = self.bus.read32(a);
                self.set_reg(rt, sext32(v));
            }
            0x2B => {
                // SW
                let a = (self.reg(rs) as u32).wrapping_add(simm as u32);
                self.bus.write32(a, self.reg(rt) as u32);
            }
            _ => return Err(CpuError::UnimplementedInstruction { pc: addr, instr }),
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // Codificadores simples para montar programas de teste.
    fn lui(rt: u32, imm: u32) -> u32 {
        (0x0F << 26) | (rt << 16) | (imm & 0xFFFF)
    }
    fn ori(rt: u32, rs: u32, imm: u32) -> u32 {
        (0x0D << 26) | (rs << 21) | (rt << 16) | (imm & 0xFFFF)
    }
    fn addiu(rt: u32, rs: u32, imm: i32) -> u32 {
        (0x09 << 26) | (rs << 21) | (rt << 16) | ((imm as u32) & 0xFFFF)
    }
    fn sw(rt: u32, base: u32, off: i32) -> u32 {
        (0x2B << 26) | (base << 21) | (rt << 16) | ((off as u32) & 0xFFFF)
    }
    fn lw(rt: u32, base: u32, off: i32) -> u32 {
        (0x23 << 26) | (base << 21) | (rt << 16) | ((off as u32) & 0xFFFF)
    }
    fn beq(rs: u32, rt: u32, off: i32) -> u32 {
        (0x04 << 26) | (rs << 21) | (rt << 16) | ((off as u32) & 0xFFFF)
    }
    fn jal(target_word: u32) -> u32 {
        (0x03 << 26) | (target_word & 0x03FF_FFFF)
    }
    const NOP: u32 = 0;

    fn cpu_with(program: &[u32]) -> Cpu {
        let mut bus = Bus::new();
        bus.load_words(0x8000_0000, program);
        Cpu::new(bus)
    }

    #[test]
    fn lui_ori_and_sign_extension() {
        // $t0 = 0x8000_1234 (sinal estendido para 64 bits)
        let mut cpu = cpu_with(&[lui(8, 0x8000), ori(8, 8, 0x1234)]);
        cpu.run(2).unwrap();
        assert_eq!(cpu.gpr[8], 0xFFFF_FFFF_8000_1234);
    }

    #[test]
    fn addiu_negative_and_store_load_round_trip() {
        // $t0 = endereço 0x8000_0100; $t1 = -5; mem[$t0] = $t1; $t2 = mem[$t0]
        let program = [
            lui(8, 0x8000),
            ori(8, 8, 0x0100),
            addiu(9, 0, -5),
            sw(9, 8, 0),
            lw(10, 8, 0),
        ];
        let mut cpu = cpu_with(&program);
        cpu.run(program.len()).unwrap();
        assert_eq!(cpu.gpr[9], 0xFFFF_FFFF_FFFF_FFFB);
        assert_eq!(cpu.gpr[10], 0xFFFF_FFFF_FFFF_FFFB);
        assert_eq!(cpu.bus.read32(0x8000_0100), 0xFFFF_FFFB);
    }

    #[test]
    fn register_zero_is_always_zero() {
        let mut cpu = cpu_with(&[addiu(0, 0, 42)]);
        cpu.run(1).unwrap();
        assert_eq!(cpu.gpr[0], 0);
    }

    #[test]
    fn taken_branch_executes_delay_slot_and_skips_fallthrough() {
        // 0: beq $0,$0,+2  -> alvo = 0x8000_000C
        // 4: addiu $t0,$0,1  (delay slot: sempre executa)
        // 8: addiu $t1,$0,7  (pulada)
        // C: addiu $t2,$0,9
        let program = [
            beq(0, 0, 2),
            addiu(8, 0, 1),
            addiu(9, 0, 7),
            addiu(10, 0, 9),
        ];
        let mut cpu = cpu_with(&program);
        cpu.run(3).unwrap();
        assert_eq!(cpu.gpr[8], 1, "delay slot deve executar");
        assert_eq!(cpu.gpr[9], 0, "instrução pulada não deve executar");
        assert_eq!(cpu.gpr[10], 9, "alvo do branch deve executar");
    }

    #[test]
    fn not_taken_branch_falls_through() {
        // $t0 = 1, $t1 = 2: beq não toma, então a próxima instrução executa normalmente.
        let program = [
            addiu(8, 0, 1),
            addiu(9, 0, 2),
            beq(8, 9, 2),
            addiu(10, 0, 0), // delay slot
            addiu(11, 0, 5), // fall-through
        ];
        let mut cpu = cpu_with(&program);
        cpu.run(5).unwrap();
        assert_eq!(cpu.gpr[11], 5);
    }

    #[test]
    fn jal_sets_return_address_and_jumps() {
        // 0x8000_0000: jal 0x8000_0010 (palavra 0x0400_0004)
        // 0x8000_0004: addiu $t0,$0,3   (delay slot)
        // 0x8000_0010: addiu $t1,$0,6
        let program = [jal(0x8000_0010 >> 2 & 0x03FF_FFFF), addiu(8, 0, 3), NOP, NOP];
        let mut bus = Bus::new();
        bus.load_words(0x8000_0000, &program);
        bus.write32(0x8000_0010, addiu(9, 0, 6));
        let mut cpu = Cpu::new(bus);
        cpu.run(3).unwrap();
        assert_eq!(cpu.gpr[31], 0xFFFF_FFFF_8000_0008, "$ra = PC + 8");
        assert_eq!(cpu.gpr[8], 3, "delay slot executa");
        assert_eq!(cpu.gpr[9], 6, "salto executa");
    }

    #[test]
    fn unknown_opcode_returns_error() {
        let mut cpu = cpu_with(&[0xFC00_0000]);
        assert_eq!(
            cpu.step(),
            Err(CpuError::UnimplementedInstruction {
                pc: 0x8000_0000,
                instr: 0xFC00_0000
            })
        );
    }
}
