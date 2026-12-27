//! CPU MIPS R4300i do Nintendo 64 (versão inicial).
//!
//! Esta primeira versão implementa um subconjunto de instruções suficiente
//! para testar busca, decodificação, execução, memória e delay slot de branch.
//! Ainda não há cache, exceções, TLB nem coprocessadores.

/// Memória física simplificada: RDRAM de 8 MiB em 0x0000_0000.
pub struct Bus {
    pub rdram: Vec<u8>,
    /// Conteúdo da cartucho (ROM), usado pelo DMA do PI.
    pub rom: Vec<u8>,
    pi_dram: u32,
    pi_cart: u32,
    pub hw: crate::hw::Hw,
    /// Registro de acessos a registradores de hardware (diagnóstico): (endereço físico, valor, escrita)
    pub hw_log: std::cell::RefCell<Vec<(u32, u32, bool)>>,
}



pub const RDRAM_SIZE: usize = 8 * 1024 * 1024;

impl Bus {
    pub fn new() -> Self {
        Bus {
            rdram: vec![0; RDRAM_SIZE],
            rom: Vec::new(),
            pi_dram: 0,
            pi_cart: 0,
            hw: crate::hw::Hw::new(),
            hw_log: std::cell::RefCell::new(Vec::new()),
        }
    }

    /// Converte endereço virtual (KSEG0/KSEG1) para físico.
    fn phys(addr: u32) -> usize {
        (addr & 0x1FFF_FFFF) as usize
    }

    pub fn read32(&self, addr: u32) -> u32 {
        let p = Self::phys(addr);
        if (0x0400_0000..0x0490_0000).contains(&p) || (0x1FC0_07C0..0x1FC0_0800).contains(&p) {
            let v = match p {
                0x0460_0000 => self.pi_dram,
                0x0460_0004 => self.pi_cart,
                _ => self.hw.read(p as u32),
            };
            let mut log = self.hw_log.borrow_mut();
            if log.len() < 100_000 {
                log.push((p as u32, v, false));
            }
            return v;
        }
        match self.rdram.get(p..p + 4) {
            Some(b) => u32::from_be_bytes(b.try_into().unwrap()),
            None => 0,
        }
    }

    pub fn write32(&mut self, addr: u32, value: u32) {
        let p = Self::phys(addr);
        if (0x0400_0000..0x0490_0000).contains(&p) || (0x1FC0_07C0..0x1FC0_0800).contains(&p) {
            match p {
                0x0460_0000 => self.pi_dram = value & 0x00FF_FFFF,
                0x0460_0004 => self.pi_cart = value,
                // WR_LEN no hardware: cartucho -> RDRAM.
                0x0460_000C => {
                    self.pi_dma_cart_to_ram(value);
                    self.hw.schedule(crate::hw::INTR_PI, 1_000);
                }
                _ => self.hw.write(p as u32, value, &mut self.rdram),
            }
            return;
        }
        if let Some(b) = self.rdram.get_mut(p..p + 4) {
            b.copy_from_slice(&value.to_be_bytes());
        }
    }

    pub fn read8(&self, addr: u32) -> u8 {
        self.rdram.get(Self::phys(addr)).copied().unwrap_or(0)
    }

    pub fn read16(&self, addr: u32) -> u16 {
        let p = Self::phys(addr);
        match self.rdram.get(p..p + 2) {
            Some(b) => u16::from_be_bytes(b.try_into().unwrap()),
            None => 0,
        }
    }

    pub fn read64(&self, addr: u32) -> u64 {
        let p = Self::phys(addr);
        match self.rdram.get(p..p + 8) {
            Some(b) => u64::from_be_bytes(b.try_into().unwrap()),
            None => 0,
        }
    }

    pub fn write8(&mut self, addr: u32, value: u8) {
        if let Some(b) = self.rdram.get_mut(Self::phys(addr)) {
            *b = value;
        }
    }

    pub fn write16(&mut self, addr: u32, value: u16) {
        let p = Self::phys(addr);
        if let Some(b) = self.rdram.get_mut(p..p + 2) {
            b.copy_from_slice(&value.to_be_bytes());
        }
    }

    pub fn write64(&mut self, addr: u32, value: u64) {
        let p = Self::phys(addr);
        if let Some(b) = self.rdram.get_mut(p..p + 8) {
            b.copy_from_slice(&value.to_be_bytes());
        }
    }

    /// DMA do PI: copia `len + 1` bytes da ROM para a RDRAM (PI_WR_LEN).
    fn pi_dma_cart_to_ram(&mut self, len_minus_1: u32) {
        let len = len_minus_1 as usize + 1;
        let src = self.pi_cart.wrapping_sub(0x1000_0000) as usize;
        let dst = self.pi_dram as usize;
        let n = len
            .min(self.rdram.len().saturating_sub(dst))
            .min(self.rom.len().saturating_sub(src));
        if n > 0 {
            self.rdram[dst..dst + n].copy_from_slice(&self.rom[src..src + n]);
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
    pub cop0: [u32; 32],
    pub fpr: [u64; 32],
    pub fcr31: u32,
    /// A instrução anterior foi um desvio (a atual está no delay slot).
    pub delay: bool,
    /// Count incrementa a cada 2 instruções, como no hardware.
    count_phase: bool,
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
            cop0: [0; 32],
            fpr: [0; 32],
            fcr31: 0,
            delay: false,
            count_phase: false,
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
        self.tick_count();
        self.bus.hw.tick();
        // IP2 = linha de interrupção do RCP (MI).
        if self.bus.hw.irq() {
            self.cop0[13] |= 1 << 10;
        } else {
            self.cop0[13] &= !(1 << 10);
        }
        if self.interrupt_pending() {
            self.take_interrupt();
            return Ok(());
        }

        let addr = self.pc;
        let instr = self.bus.read32(addr);

        // Avança o pipeline de dois estágios: a instrução em `next_pc` vira a atual.
        self.pc = self.next_pc;
        self.next_pc = self.next_pc.wrapping_add(4);

        let branch = is_branch(instr);
        let result = self.execute(addr, instr);
        self.delay = branch;
        result
    }

    /// Incrementa Count a cada duas instruções e marca IP7 quando Count == Compare.
    fn tick_count(&mut self) {
        self.count_phase = !self.count_phase;
        if self.count_phase {
            self.cop0[9] = self.cop0[9].wrapping_add(1);
            if self.cop0[9] == self.cop0[11] {
                self.cop0[13] |= 1 << 15;
            }
        }
    }

    /// Há interrupção habilitada e pendente? (IE = 1, EXL = 0, ERL = 0, IP & IM != 0)
    fn interrupt_pending(&self) -> bool {
        let status = self.cop0[12];
        let cause = self.cop0[13];
        let enabled = status & 1 != 0 && status & 0x6 == 0;
        enabled && (cause & status & 0xFF00) != 0
    }

    /// Entra no tratamento de interrupção (código 0) pelo vetor geral.
    fn take_interrupt(&mut self) {
        let pc = self.pc;
        if self.delay {
            self.cop0[14] = pc.wrapping_sub(4); // EPC aponta para o desvio
            self.cop0[13] |= 1 << 31;           // BD
        } else {
            self.cop0[14] = pc;
            self.cop0[13] &= !(1 << 31);
        }
        self.cop0[13] &= !0x7C;                 // ExcCode = 0 (interrupção)
        self.cop0[12] |= 0x2;                   // EXL
        let vector = if self.cop0[12] & (1 << 22) != 0 { 0xBFC0_0380 } else { 0x8000_0180 };
        self.pc = vector;
        self.next_pc = vector.wrapping_add(4);
        self.delay = false;
    }

    /// Executa `n` instruções ou para no primeiro erro.
    pub fn run(&mut self, n: usize) -> Result<(), CpuError> {
        for _ in 0..n {
            self.step()?;
        }
        Ok(())
    }

    /// Desvio condicional. Com `likely`, se não for tomado, anula o delay slot.
    fn branch(&mut self, addr: u32, cond: bool, likely: bool, offset: i32) {
        if cond {
            self.next_pc = addr.wrapping_add(4).wrapping_add((offset << 2) as u32);
        } else if likely {
            self.pc = addr.wrapping_add(8);
            self.next_pc = addr.wrapping_add(12);
        }
    }

    /// Lê um registrador de FPU de 32 bits respeitando Status.FR.
    fn get_s(&self, i: u32) -> u32 {
        if self.cop0[12] & (1 << 26) == 0 && i & 1 != 0 {
            (self.fpr[(i - 1) as usize] >> 32) as u32
        } else {
            self.fpr[i as usize] as u32
        }
    }

    fn set_s(&mut self, i: u32, v: u32) {
        if self.cop0[12] & (1 << 26) == 0 && i & 1 != 0 {
            let r = &mut self.fpr[(i - 1) as usize];
            *r = (*r & 0x0000_0000_FFFF_FFFF) | ((v as u64) << 32);
        } else {
            let r = &mut self.fpr[i as usize];
            *r = (*r & 0xFFFF_FFFF_0000_0000) | v as u64;
        }
    }

    /// Aritmética e comparação de ponto flutuante (fmt: 0x10 = S, 0x11 = D, 0x14 = W).
    fn cop1_fmt(&mut self, fmt: u32, funct: u32, fd: u32, fs: u32, ft: u32) -> Result<(), CpuError> {
        let fs_s = f32::from_bits(self.get_s(fs));
        let ft_s = f32::from_bits(self.get_s(ft));
        let fs_d = f64::from_bits(self.fpr[fs as usize]);
        let ft_d = f64::from_bits(self.fpr[ft as usize]);
        let fs_w = self.get_s(fs) as i32;
        let fd_u = fd as usize;

        // Comparação C.cond (funct 0x30..0x3F): cond = funct & 7.
        if funct & 0x30 == 0x30 {
            let (less, equal, unordered) = match fmt {
                0x10 => (fs_s < ft_s, fs_s == ft_s, fs_s.is_nan() || ft_s.is_nan()),
                _ => (fs_d < ft_d, fs_d == ft_d, fs_d.is_nan() || ft_d.is_nan()),
            };
            let cond = funct & 7;
            let flag = (cond & 4 != 0 && less) || (cond & 2 != 0 && equal) || (cond & 1 != 0 && unordered);
            if flag {
                self.fcr31 |= 1 << 23;
            } else {
                self.fcr31 &= !(1 << 23);
            }
            return Ok(());
        }

        match (fmt, funct) {
            // Single
            (0x10, 0x00) => self.set_s(fd, (fs_s + ft_s).to_bits()),
            (0x10, 0x01) => self.set_s(fd, (fs_s - ft_s).to_bits()),
            (0x10, 0x02) => self.set_s(fd, (fs_s * ft_s).to_bits()),
            (0x10, 0x03) => self.set_s(fd, (fs_s / ft_s).to_bits()),
            (0x10, 0x04) => self.set_s(fd, fs_s.sqrt().to_bits()),
            (0x10, 0x05) => self.set_s(fd, fs_s.abs().to_bits()),
            (0x10, 0x06) => self.set_s(fd, self.get_s(fs)),
            (0x10, 0x07) => self.set_s(fd, (-fs_s).to_bits()),
            (0x10, 0x21) => self.fpr[fd_u] = (fs_s as f64).to_bits(),
            (0x10, 0x24) => self.set_s(fd, (fs_s.round_ties_even() as i32) as u32),
            (0x10, 0x0D) => self.set_s(fd, (fs_s.trunc() as i32) as u32),
            (0x10, 0x0C) => self.set_s(fd, (fs_s.round_ties_even() as i32) as u32),
            (0x10, 0x0E) => self.set_s(fd, (fs_s.ceil() as i32) as u32),
            (0x10, 0x0F) => self.set_s(fd, (fs_s.floor() as i32) as u32),
            // Double
            (0x11, 0x00) => self.fpr[fd_u] = (fs_d + ft_d).to_bits(),
            (0x11, 0x01) => self.fpr[fd_u] = (fs_d - ft_d).to_bits(),
            (0x11, 0x02) => self.fpr[fd_u] = (fs_d * ft_d).to_bits(),
            (0x11, 0x03) => self.fpr[fd_u] = (fs_d / ft_d).to_bits(),
            (0x11, 0x04) => self.fpr[fd_u] = fs_d.sqrt().to_bits(),
            (0x11, 0x05) => self.fpr[fd_u] = fs_d.abs().to_bits(),
            (0x11, 0x06) => self.fpr[fd_u] = self.fpr[fs as usize],
            (0x11, 0x07) => self.fpr[fd_u] = (-fs_d).to_bits(),
            (0x11, 0x20) => self.set_s(fd, (fs_d as f32).to_bits()),
            (0x11, 0x24) => self.set_s(fd, (fs_d.round_ties_even() as i32) as u32),
            (0x11, 0x0D) => self.set_s(fd, (fs_d.trunc() as i32) as u32),
            (0x11, 0x0C) => self.set_s(fd, (fs_d.round_ties_even() as i32) as u32),
            (0x11, 0x0E) => self.set_s(fd, (fs_d.ceil() as i32) as u32),
            (0x11, 0x0F) => self.set_s(fd, (fs_d.floor() as i32) as u32),
            // Word (inteiro)
            (0x14, 0x20) => self.set_s(fd, (fs_w as f32).to_bits()),
            (0x14, 0x21) => self.fpr[fd_u] = (fs_w as f64).to_bits(),
            _ => return Err(CpuError::UnimplementedInstruction { pc: 0, instr: 0 }),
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
        let uimm = imm as u64;
        let target = instr & 0x03FF_FFFF;

        let rs_v = self.reg(rs);
        let rt_v = self.reg(rt);
        let rs32 = rs_v as u32;
        let rt32 = rt_v as u32;
        let ea = rs32.wrapping_add(simm as u32);
        let unimpl = CpuError::UnimplementedInstruction { pc: addr, instr };

        match op {
            // SPECIAL
            0x00 => match funct {
                0x00 => self.set_reg(rd, sext32(rt32 << sa)), // SLL (NOP com rd = rt = 0)
                0x02 => self.set_reg(rd, sext32(rt32 >> sa)), // SRL
                0x03 => self.set_reg(rd, sext32(((rt32 as i32) >> sa) as u32)), // SRA
                0x04 => self.set_reg(rd, sext32(rt32 << (rs32 & 31))), // SLLV
                0x06 => self.set_reg(rd, sext32(rt32 >> (rs32 & 31))), // SRLV
                0x07 => self.set_reg(rd, sext32(((rt32 as i32) >> (rs32 & 31)) as u32)), // SRAV
                0x08 => self.next_pc = rs32, // JR
                0x09 => {
                    // JALR
                    let t = rs32;
                    self.set_reg(rd, sext32(addr.wrapping_add(8)));
                    self.next_pc = t;
                }
                0x0F => {} // SYNC
                0x10 => self.set_reg(rd, self.hi), // MFHI
                0x11 => self.hi = rs_v,            // MTHI
                0x12 => self.set_reg(rd, self.lo), // MFLO
                0x13 => self.lo = rs_v,            // MTLO
                0x14 => self.set_reg(rd, rt_v << (rs_v & 63)), // DSLLV
                0x16 => self.set_reg(rd, rt_v >> (rs_v & 63)), // DSRLV
                0x17 => self.set_reg(rd, ((rt_v as i64) >> (rs_v & 63)) as u64), // DSRAV
                0x18 => {
                    // MULT
                    let p = (rs32 as i32 as i64) * (rt32 as i32 as i64);
                    self.lo = sext32(p as u32);
                    self.hi = sext32((p >> 32) as u32);
                }
                0x19 => {
                    // MULTU
                    let p = (rs32 as u64) * (rt32 as u64);
                    self.lo = sext32(p as u32);
                    self.hi = sext32((p >> 32) as u32);
                }
                0x1A => {
                    // DIV
                    let a = rs32 as i32;
                    let b = rt32 as i32;
                    if b == 0 {
                        self.lo = if a < 0 { 1 } else { u64::MAX };
                        self.hi = sext32(a as u32);
                    } else if a == i32::MIN && b == -1 {
                        self.lo = sext32(a as u32);
                        self.hi = 0;
                    } else {
                        self.lo = sext32((a / b) as u32);
                        self.hi = sext32((a % b) as u32);
                    }
                }
                0x1B => {
                    // DIVU
                    if rt32 == 0 {
                        self.lo = u64::MAX;
                        self.hi = sext32(rs32);
                    } else {
                        self.lo = sext32(rs32 / rt32);
                        self.hi = sext32(rs32 % rt32);
                    }
                }
                0x1C => {
                    // DMULT
                    let p = (rs_v as i64 as i128) * (rt_v as i64 as i128);
                    self.lo = p as u64;
                    self.hi = (p >> 64) as u64;
                }
                0x1D => {
                    // DMULTU
                    let p = (rs_v as u128) * (rt_v as u128);
                    self.lo = p as u64;
                    self.hi = (p >> 64) as u64;
                }
                0x1E => {
                    // DDIV
                    let a = rs_v as i64;
                    let b = rt_v as i64;
                    if b == 0 {
                        self.lo = if a < 0 { 1 } else { u64::MAX };
                        self.hi = a as u64;
                    } else if a == i64::MIN && b == -1 {
                        self.lo = a as u64;
                        self.hi = 0;
                    } else {
                        self.lo = (a / b) as u64;
                        self.hi = (a % b) as u64;
                    }
                }
                0x1F => {
                    // DDIVU
                    if rt_v == 0 {
                        self.lo = u64::MAX;
                        self.hi = rs_v;
                    } else {
                        self.lo = rs_v / rt_v;
                        self.hi = rs_v % rt_v;
                    }
                }
                0x20 | 0x21 => self.set_reg(rd, sext32(rs32.wrapping_add(rt32))), // ADD, ADDU (sem exceção de overflow)
                0x22 => self.set_reg(rd, sext32(rs32.wrapping_sub(rt32))), // SUB
                0x23 => self.set_reg(rd, sext32(rs32.wrapping_sub(rt32))), // SUBU
                0x24 => self.set_reg(rd, rs_v & rt_v),                     // AND
                0x25 => self.set_reg(rd, rs_v | rt_v),                     // OR
                0x26 => self.set_reg(rd, rs_v ^ rt_v),                     // XOR
                0x27 => self.set_reg(rd, !(rs_v | rt_v)),                  // NOR
                0x2A => self.set_reg(rd, ((rs_v as i64) < (rt_v as i64)) as u64), // SLT
                0x2B => self.set_reg(rd, (rs_v < rt_v) as u64),            // SLTU
                0x2C | 0x2D => self.set_reg(rd, rs_v.wrapping_add(rt_v)),  // DADD, DADDU
                0x2E | 0x2F => self.set_reg(rd, rs_v.wrapping_sub(rt_v)),  // DSUB, DSUBU
                0x38 => self.set_reg(rd, rt_v << sa),                      // DSLL
                0x3A => self.set_reg(rd, rt_v >> sa),                      // DSRL
                0x3B => self.set_reg(rd, ((rt_v as i64) >> sa) as u64),    // DSRA
                0x3C => self.set_reg(rd, rt_v << (sa + 32)),               // DSLL32
                0x3E => self.set_reg(rd, rt_v >> (sa + 32)),               // DSRL32
                0x3F => self.set_reg(rd, ((rt_v as i64) >> (sa + 32)) as u64), // DSRA32
                _ => return Err(unimpl),
            },
            // REGIMM
            0x01 => match rt {
                0x00 | 0x01 | 0x02 | 0x03 | 0x10 | 0x11 | 0x12 | 0x13 => {
                    let likely = rt & 0x02 != 0;
                    let link = rt & 0x10 != 0;
                    let negative = (rs_v as i64) < 0;
                    let cond = if rt & 0x01 == 0 { negative } else { !negative };
                    if link {
                        self.set_reg(31, sext32(addr.wrapping_add(8)));
                    }
                    self.branch(addr, cond, likely, simm);
                }
                _ => return Err(unimpl),
            },
            0x02 => self.next_pc = (addr.wrapping_add(4) & 0xF000_0000) | (target << 2), // J
            0x03 => {
                // JAL
                self.set_reg(31, sext32(addr.wrapping_add(8)));
                self.next_pc = (addr.wrapping_add(4) & 0xF000_0000) | (target << 2);
            }
            0x04 => self.branch(addr, rs_v == rt_v, false, simm), // BEQ
            0x05 => self.branch(addr, rs_v != rt_v, false, simm), // BNE
            0x06 => self.branch(addr, (rs_v as i64) <= 0, false, simm), // BLEZ
            0x07 => self.branch(addr, (rs_v as i64) > 0, false, simm),  // BGTZ
            0x14 => self.branch(addr, rs_v == rt_v, true, simm), // BEQL
            0x15 => self.branch(addr, rs_v != rt_v, true, simm), // BNEL
            0x16 => self.branch(addr, (rs_v as i64) <= 0, true, simm), // BLEZL
            0x17 => self.branch(addr, (rs_v as i64) > 0, true, simm),  // BGTZL
            0x08 => self.set_reg(rt, sext32(rs32.wrapping_add(simm as u32))), // ADDI
            0x09 => self.set_reg(rt, sext32(rs32.wrapping_add(simm as u32))), // ADDIU
            0x0A => self.set_reg(rt, ((rs_v as i64) < (simm as i64)) as u64), // SLTI
            0x0B => self.set_reg(rt, (rs_v < (simm as i64 as u64)) as u64),   // SLTIU
            0x0C => self.set_reg(rt, rs_v & uimm),                            // ANDI
            0x0D => self.set_reg(rt, rs_v | uimm),                            // ORI
            0x0E => self.set_reg(rt, rs_v ^ uimm),                            // XORI
            0x0F => self.set_reg(rt, sext32(imm << 16)),                      // LUI
            0x18 | 0x19 => self.set_reg(rt, rs_v.wrapping_add(simm as i64 as u64)), // DADDI, DADDIU
            0x20 => self.set_reg(rt, self.bus.read8(ea) as i8 as i64 as u64), // LB
            0x21 => self.set_reg(rt, self.bus.read16(ea) as i16 as i64 as u64), // LH
            0x23 => self.set_reg(rt, sext32(self.bus.read32(ea))),            // LW
            0x24 => self.set_reg(rt, self.bus.read8(ea) as u64),              // LBU
            0x25 => self.set_reg(rt, self.bus.read16(ea) as u64),             // LHU
            0x27 => self.set_reg(rt, self.bus.read32(ea) as u64),             // LWU
            0x37 => self.set_reg(rt, self.bus.read64(ea)),                    // LD
            0x28 => self.bus.write8(ea, rt_v as u8),                          // SB
            0x29 => self.bus.write16(ea, rt_v as u16),                        // SH
            0x2B => self.bus.write32(ea, rt32),                               // SW
            0x3F => self.bus.write64(ea, rt_v),                               // SD
            0x2F => {}                                                        // CACHE (ignorado)
            // COP0
            0x10 => match rs {
                0x00 => self.set_reg(rt, sext32(self.cop0[rd as usize])), // MFC0
                0x04 => {
                    // MTC0
                    self.cop0[rd as usize] = rt32;
                    if rd == 11 {
                        self.cop0[13] &= !(1 << 15); // escrever em Compare limpa IP7
                    }
                }
                0x10 => match funct {
                    0x18 => {
                        // ERET: volta ao EPC sem delay slot
                        let epc = self.cop0[14];
                        self.cop0[12] &= !0x2; // limpa EXL
                        self.pc = epc;
                        self.next_pc = epc.wrapping_add(4);
                        self.delay = false;
                    }
                    0x01 | 0x02 | 0x06 | 0x08 => {} // TLBR, TLBWI, TLBWR, TLBP (sem TLB ainda)
                    _ => return Err(unimpl),
                },
                _ => return Err(unimpl),
            },
            // COP1
            0x11 => match rs {
                0x00 => self.set_reg(rt, sext32(self.get_s(rd))), // MFC1
                0x01 => self.set_reg(rt, self.fpr[rd as usize]),                // DMFC1
                0x02 => self.set_reg(rt, sext32(if rd == 31 { self.fcr31 } else { 0 })), // CFC1
                0x04 => self.set_s(rd, rt32),                    // MTC1
                0x05 => self.fpr[rd as usize] = rt_v,                           // DMTC1
                0x06 => {
                    if rd == 31 {
                        self.fcr31 = rt32; // CTC1
                    }
                }
                0x08 => {
                    // BC1F / BC1T / BC1FL / BC1TL
                    let cond = self.fcr31 & (1 << 23) != 0;
                    let likely = rt & 2 != 0;
                    let want = rt & 1 != 0;
                    self.branch(addr, cond == want, likely, simm);
                }
                0x10 | 0x11 | 0x14 => {
                    // fmt, funct, fd = sa, fs = rd, ft = rt
                    if self.cop1_fmt(rs, funct, sa, rd, rt).is_err() {
                        return Err(unimpl);
                    }
                }
                _ => return Err(unimpl),
            },
            // COP1X (acessos indexados)
            0x13 => {
                let fd = sa;
                let fs = rd;
                let a = rs_v.wrapping_add(rt_v) as u32;
                match funct {
                    0x00 => self.fpr[fd as usize] = self.bus.read32(a) as u64, // LWXC1
                    0x01 => self.fpr[fd as usize] = self.bus.read64(a),        // LDXC1
                    0x08 => self.bus.write32(a, self.fpr[fs as usize] as u32), // SWXC1
                    0x09 => self.bus.write64(a, self.fpr[fs as usize]),        // SDXC1
                    _ => return Err(unimpl),
                }
            }
            0x31 => {
                let v = self.bus.read32(ea);
                self.set_s(rt, v);
            } // LWC1
            0x35 => self.fpr[rt as usize] = self.bus.read64(ea),        // LDC1
            0x39 => {
                let v = self.get_s(rt);
                self.bus.write32(ea, v);
            } // SWC1
            0x3D => self.bus.write64(ea, self.fpr[rt as usize]),        // SDC1
            0x33 => {}                                                        // PREF (ignorado)
            // Acessos não alinhados (LWL, LWR, SWL, SWR, LDL, LDR, SDL, SDR)
            0x22 => {
                let n = ea & 3;
                let w = self.bus.read32(ea & !3);
                let sh = 8 * n;
                let v = (w << sh) | (rt32 & ((1u32 << sh) - 1));
                self.set_reg(rt, sext32(v));
            }
            0x26 => {
                let n = ea & 3;
                let w = self.bus.read32(ea & !3);
                let sh = 8 * (3 - n);
                let v = (w >> sh) | (rt32 & !(0xFFFF_FFFFu32 >> sh));
                self.set_reg(rt, sext32(v));
            }
            0x2A => {
                let n = ea & 3;
                let base = ea & !3;
                let w = self.bus.read32(base);
                let sh = 8 * n;
                let v = (rt32 >> sh) | (w & !(0xFFFF_FFFFu32 >> sh));
                self.bus.write32(base, v);
            }
            0x2E => {
                let n = ea & 3;
                let base = ea & !3;
                let w = self.bus.read32(base);
                let sh = 8 * (3 - n);
                let v = (rt32 << sh) | (w & ((1u32 << sh) - 1));
                self.bus.write32(base, v);
            }
            0x1A => {
                let n = ea & 7;
                let dw = self.bus.read64(ea & !7);
                let sh = 8 * n;
                let v = (dw << sh) | (rt_v & ((1u64 << sh) - 1));
                self.set_reg(rt, v);
            }
            0x1B => {
                let n = ea & 7;
                let dw = self.bus.read64(ea & !7);
                let sh = 8 * (7 - n);
                let v = (dw >> sh) | (rt_v & !(u64::MAX >> sh));
                self.set_reg(rt, v);
            }
            0x2C => {
                let n = ea & 7;
                let base = ea & !7;
                let dw = self.bus.read64(base);
                let sh = 8 * n;
                let v = (rt_v >> sh) | (dw & !(u64::MAX >> sh));
                self.bus.write64(base, v);
            }
            0x2D => {
                let n = ea & 7;
                let base = ea & !7;
                let dw = self.bus.read64(base);
                let sh = 8 * (7 - n);
                let v = (rt_v << sh) | (dw & ((1u64 << sh) - 1));
                self.bus.write64(base, v);
            }
            0x30 => self.set_reg(rt, sext32(self.bus.read32(ea))),            // LL (sem reserva)
            0x34 => self.set_reg(rt, self.bus.read64(ea)),                    // LLD (sem reserva)
            0x38 => {
                // SC: sempre bem-sucedido nesta versão
                self.bus.write32(ea, rt32);
                self.set_reg(rt, 1);
            }
            0x3C => {
                // SCD: sempre bem-sucedido nesta versão
                self.bus.write64(ea, rt_v);
                self.set_reg(rt, 1);
            }
            _ => return Err(unimpl),
        }
        Ok(())
    }
}

/// Indica se a instrução é um desvio (com delay slot).
fn is_branch(instr: u32) -> bool {
    match instr >> 26 {
        0x01 | 0x02 | 0x03 | 0x04..=0x07 | 0x14..=0x17 => true,
        0x00 => matches!(instr & 0x3F, 0x08 | 0x09),
        0x11 => (instr >> 21) & 31 == 8,
        _ => false,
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

    fn r_type(rs: u32, rt: u32, funct: u32) -> u32 {
        (rs << 21) | (rt << 16) | funct
    }

    #[test]
    fn branch_likely_not_taken_nullifies_delay_slot() {
        // BEQL não tomado: o delay slot não executa, a execução pula para o próximo.
        let beql = (0x14 << 26) | (8 << 21) | (9 << 16) | 2;
        let program = [addiu(8, 0, 1), addiu(9, 0, 2), beql, addiu(10, 0, 5), addiu(11, 0, 6)];
        let mut cpu = cpu_with(&program);
        cpu.run(4).unwrap();
        assert_eq!(cpu.gpr[10], 0, "delay slot anulado");
        assert_eq!(cpu.gpr[11], 6);
    }

    #[test]
    fn mult_and_div_fill_hi_and_lo() {
        let mflo = |rd: u32| (rd << 11) | 0x12;
        let mfhi = |rd: u32| (rd << 11) | 0x10;
        // -3 * 7 = -21 (HI = -1 em 64 bits)
        let program = [
            addiu(8, 0, -3),
            addiu(9, 0, 7),
            r_type(8, 9, 0x18),
            mflo(10),
            mfhi(11),
        ];
        let mut cpu = cpu_with(&program);
        cpu.run(5).unwrap();
        assert_eq!(cpu.gpr[10], (-21i64) as u64);
        assert_eq!(cpu.gpr[11], u64::MAX);

        // -7 / 2 = -3, resto -1
        let program = [
            addiu(8, 0, -7),
            addiu(9, 0, 2),
            r_type(8, 9, 0x1A),
            mflo(10),
            mfhi(11),
        ];
        let mut cpu = cpu_with(&program);
        cpu.run(5).unwrap();
        assert_eq!(cpu.gpr[10], (-3i64) as u64);
        assert_eq!(cpu.gpr[11], (-1i64) as u64);
    }

    #[test]
    fn timer_interrupt_is_taken_when_enabled() {
        let program = [NOP; 16];
        let mut cpu = cpu_with(&program);
        cpu.cop0[12] = 0x8000 | 1; // IM7 + IE
        cpu.cop0[11] = 3;          // Compare
        cpu.run(20).unwrap();
        assert_ne!(cpu.cop0[12] & 0x2, 0, "EXL deve estar setado após a interrupção");
        assert!((0x8000_0000..0x8000_0040).contains(&cpu.cop0[14]), "EPC dentro do programa");
        assert_eq!(cpu.cop0[13] & 0x7C, 0, "ExcCode deve ser 0 (interrupção)");
    }

    #[test]
    fn unknown_opcode_returns_error() {
        let mut cpu = cpu_with(&[0xF800_0000]);
        assert_eq!(
            cpu.step(),
            Err(CpuError::UnimplementedInstruction {
                pc: 0x8000_0000,
                instr: 0xF800_0000
            })
        );
    }
}
