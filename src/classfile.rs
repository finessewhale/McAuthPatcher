//! Minimal JVM class file reader/writer: enough to edit the constant pool,
//! rewrite call sites in place and replace method bodies.

use anyhow::{Context, Result, bail};

#[derive(Clone, Debug, PartialEq)]
pub enum Cp {
    Unusable,
    Utf8(Vec<u8>),
    Integer(u32),
    Float(u32),
    Long(u64),
    Double(u64),
    Class(u16),
    String(u16),
    Fieldref(u16, u16),
    Methodref(u16, u16),
    InterfaceMethodref(u16, u16),
    NameAndType(u16, u16),
    MethodHandle(u8, u16),
    MethodType(u16),
    Dynamic(u16, u16),
    InvokeDynamic(u16, u16),
    Module(u16),
    Package(u16),
}

#[derive(Clone, Debug)]
pub struct Attribute {
    pub name: u16,
    pub data: Vec<u8>,
}

#[derive(Clone, Debug)]
pub struct Member {
    pub access: u16,
    pub name: u16,
    pub desc: u16,
    pub attrs: Vec<Attribute>,
}

#[derive(Clone, Debug)]
pub struct ClassFile {
    pub minor: u16,
    pub major: u16,
    pub cp: Vec<Cp>,
    pub access: u16,
    pub this_class: u16,
    pub super_class: u16,
    pub interfaces: Vec<u16>,
    pub fields: Vec<Member>,
    pub methods: Vec<Member>,
    pub attrs: Vec<Attribute>,
}

pub struct Code {
    pub max_stack: u16,
    pub max_locals: u16,
    pub code: Vec<u8>,
    pub exceptions: Vec<u8>,
    pub attrs: Vec<Attribute>,
}

struct Reader<'a> {
    d: &'a [u8],
    p: usize,
}

impl<'a> Reader<'a> {
    fn bytes(&mut self, n: usize) -> Result<&'a [u8]> {
        let end = self.p.checked_add(n).filter(|&e| e <= self.d.len());
        let end = end.context("unexpected end of class file")?;
        let s = &self.d[self.p..end];
        self.p = end;
        Ok(s)
    }
    fn u8(&mut self) -> Result<u8> {
        Ok(self.bytes(1)?[0])
    }
    fn u16(&mut self) -> Result<u16> {
        let b = self.bytes(2)?;
        Ok(u16::from_be_bytes([b[0], b[1]]))
    }
    fn u32(&mut self) -> Result<u32> {
        let b = self.bytes(4)?;
        Ok(u32::from_be_bytes([b[0], b[1], b[2], b[3]]))
    }
    fn attrs(&mut self) -> Result<Vec<Attribute>> {
        let n = self.u16()?;
        (0..n)
            .map(|_| {
                let name = self.u16()?;
                let len = self.u32()? as usize;
                Ok(Attribute { name, data: self.bytes(len)?.to_vec() })
            })
            .collect()
    }
    fn members(&mut self) -> Result<Vec<Member>> {
        let n = self.u16()?;
        (0..n)
            .map(|_| {
                Ok(Member {
                    access: self.u16()?,
                    name: self.u16()?,
                    desc: self.u16()?,
                    attrs: self.attrs()?,
                })
            })
            .collect()
    }
}

#[derive(Default)]
struct Writer(Vec<u8>);

impl Writer {
    fn u8(&mut self, v: u8) {
        self.0.push(v);
    }
    fn u16(&mut self, v: u16) {
        self.0.extend_from_slice(&v.to_be_bytes());
    }
    fn u32(&mut self, v: u32) {
        self.0.extend_from_slice(&v.to_be_bytes());
    }
    fn attrs(&mut self, attrs: &[Attribute]) {
        self.u16(attrs.len() as u16);
        for a in attrs {
            self.u16(a.name);
            self.u32(a.data.len() as u32);
            self.0.extend_from_slice(&a.data);
        }
    }
    fn members(&mut self, ms: &[Member]) {
        self.u16(ms.len() as u16);
        for m in ms {
            self.u16(m.access);
            self.u16(m.name);
            self.u16(m.desc);
            self.attrs(&m.attrs);
        }
    }
}

/// Encodes a Rust string as JVM "modified UTF-8".
pub fn to_mutf8(s: &str) -> Vec<u8> {
    let mut out = Vec::with_capacity(s.len());
    for unit in s.encode_utf16() {
        match unit {
            0x0001..=0x007F => out.push(unit as u8),
            0x0000 | 0x0080..=0x07FF => {
                out.push(0xC0 | (unit >> 6) as u8);
                out.push(0x80 | (unit & 0x3F) as u8);
            }
            _ => {
                out.push(0xE0 | (unit >> 12) as u8);
                out.push(0x80 | ((unit >> 6) & 0x3F) as u8);
                out.push(0x80 | (unit & 0x3F) as u8);
            }
        }
    }
    out
}

impl ClassFile {
    pub fn parse(data: &[u8]) -> Result<Self> {
        let mut r = Reader { d: data, p: 0 };
        if r.u32()? != 0xCAFEBABE {
            bail!("not a class file");
        }
        let minor = r.u16()?;
        let major = r.u16()?;
        let count = r.u16()? as usize;
        let mut cp = vec![Cp::Unusable];
        while cp.len() < count {
            let tag = r.u8()?;
            let e = match tag {
                1 => {
                    let l = r.u16()? as usize;
                    Cp::Utf8(r.bytes(l)?.to_vec())
                }
                3 => Cp::Integer(r.u32()?),
                4 => Cp::Float(r.u32()?),
                5 | 6 => {
                    let v = ((r.u32()? as u64) << 32) | r.u32()? as u64;
                    cp.push(if tag == 5 { Cp::Long(v) } else { Cp::Double(v) });
                    Cp::Unusable
                }
                7 => Cp::Class(r.u16()?),
                8 => Cp::String(r.u16()?),
                9 => Cp::Fieldref(r.u16()?, r.u16()?),
                10 => Cp::Methodref(r.u16()?, r.u16()?),
                11 => Cp::InterfaceMethodref(r.u16()?, r.u16()?),
                12 => Cp::NameAndType(r.u16()?, r.u16()?),
                15 => Cp::MethodHandle(r.u8()?, r.u16()?),
                16 => Cp::MethodType(r.u16()?),
                17 => Cp::Dynamic(r.u16()?, r.u16()?),
                18 => Cp::InvokeDynamic(r.u16()?, r.u16()?),
                19 => Cp::Module(r.u16()?),
                20 => Cp::Package(r.u16()?),
                t => bail!("unknown constant pool tag {t}"),
            };
            cp.push(e);
        }
        let access = r.u16()?;
        let this_class = r.u16()?;
        let super_class = r.u16()?;
        let n = r.u16()?;
        let interfaces = (0..n).map(|_| r.u16()).collect::<Result<_>>()?;
        let fields = r.members()?;
        let methods = r.members()?;
        let attrs = r.attrs()?;
        Ok(ClassFile { minor, major, cp, access, this_class, super_class, interfaces, fields, methods, attrs })
    }

    pub fn to_bytes(&self) -> Vec<u8> {
        let mut w = Writer::default();
        w.u32(0xCAFEBABE);
        w.u16(self.minor);
        w.u16(self.major);
        w.u16(self.cp.len() as u16);
        let mut i = 1;
        while i < self.cp.len() {
            match &self.cp[i] {
                Cp::Unusable => {}
                Cp::Utf8(b) => {
                    w.u8(1);
                    w.u16(b.len() as u16);
                    w.0.extend_from_slice(b);
                }
                Cp::Integer(v) => { w.u8(3); w.u32(*v) }
                Cp::Float(v) => { w.u8(4); w.u32(*v) }
                Cp::Long(v) | Cp::Double(v) => {
                    w.u8(if matches!(self.cp[i], Cp::Long(_)) { 5 } else { 6 });
                    w.u32((v >> 32) as u32);
                    w.u32(*v as u32);
                }
                Cp::Class(a) => { w.u8(7); w.u16(*a) }
                Cp::String(a) => { w.u8(8); w.u16(*a) }
                Cp::Fieldref(a, b) => { w.u8(9); w.u16(*a); w.u16(*b) }
                Cp::Methodref(a, b) => { w.u8(10); w.u16(*a); w.u16(*b) }
                Cp::InterfaceMethodref(a, b) => { w.u8(11); w.u16(*a); w.u16(*b) }
                Cp::NameAndType(a, b) => { w.u8(12); w.u16(*a); w.u16(*b) }
                Cp::MethodHandle(a, b) => { w.u8(15); w.u8(*a); w.u16(*b) }
                Cp::MethodType(a) => { w.u8(16); w.u16(*a) }
                Cp::Dynamic(a, b) => { w.u8(17); w.u16(*a); w.u16(*b) }
                Cp::InvokeDynamic(a, b) => { w.u8(18); w.u16(*a); w.u16(*b) }
                Cp::Module(a) => { w.u8(19); w.u16(*a) }
                Cp::Package(a) => { w.u8(20); w.u16(*a) }
            }
            i += 1;
        }
        w.u16(self.access);
        w.u16(self.this_class);
        w.u16(self.super_class);
        w.u16(self.interfaces.len() as u16);
        for i in &self.interfaces {
            w.u16(*i);
        }
        w.members(&self.fields);
        w.members(&self.methods);
        w.attrs(&self.attrs);
        w.0
    }

    pub fn utf8(&self, idx: u16) -> String {
        match self.cp.get(idx as usize) {
            Some(Cp::Utf8(b)) => String::from_utf8_lossy(b).into_owned(),
            _ => String::new(),
        }
    }

    pub fn class_name(&self, idx: u16) -> String {
        match self.cp.get(idx as usize) {
            Some(Cp::Class(n)) => self.utf8(*n),
            _ => String::new(),
        }
    }

    pub fn this_name(&self) -> String {
        self.class_name(self.this_class)
    }

    /// (owner, name, descriptor) of a Fieldref/Methodref/InterfaceMethodref.
    pub fn member_ref(&self, idx: u16) -> Option<(String, String, String)> {
        let (c, nat) = match self.cp.get(idx as usize)? {
            Cp::Fieldref(c, n) | Cp::Methodref(c, n) | Cp::InterfaceMethodref(c, n) => (*c, *n),
            _ => return None,
        };
        match self.cp.get(nat as usize)? {
            Cp::NameAndType(n, d) => Some((self.class_name(c), self.utf8(*n), self.utf8(*d))),
            _ => None,
        }
    }

    fn find_or_add(&mut self, e: Cp) -> Result<u16> {
        if let Some(i) = self.cp.iter().position(|x| *x == e) {
            return Ok(i as u16);
        }
        if self.cp.len() >= 0xFFFF {
            bail!("constant pool overflow");
        }
        self.cp.push(e);
        Ok((self.cp.len() - 1) as u16)
    }

    pub fn add_utf8(&mut self, s: &str) -> Result<u16> {
        self.find_or_add(Cp::Utf8(to_mutf8(s)))
    }

    pub fn add_class(&mut self, name: &str) -> Result<u16> {
        let n = self.add_utf8(name)?;
        self.find_or_add(Cp::Class(n))
    }

    fn add_nat(&mut self, name: &str, desc: &str) -> Result<u16> {
        let n = self.add_utf8(name)?;
        let d = self.add_utf8(desc)?;
        self.find_or_add(Cp::NameAndType(n, d))
    }

    pub fn add_methodref(&mut self, owner: &str, name: &str, desc: &str) -> Result<u16> {
        let c = self.add_class(owner)?;
        let nat = self.add_nat(name, desc)?;
        self.find_or_add(Cp::Methodref(c, nat))
    }

    pub fn add_fieldref(&mut self, owner: &str, name: &str, desc: &str) -> Result<u16> {
        let c = self.add_class(owner)?;
        let nat = self.add_nat(name, desc)?;
        self.find_or_add(Cp::Fieldref(c, nat))
    }

    /// Replaces the bytes of an existing Utf8 entry. Returns the number of entries changed.
    pub fn replace_utf8(&mut self, from: &str, to: &str) -> usize {
        let from = to_mutf8(from);
        let mut n = 0;
        for e in &mut self.cp {
            if let Cp::Utf8(b) = e {
                if *b == from {
                    *b = to_mutf8(to);
                    n += 1;
                }
            }
        }
        n
    }

    /// Indices of String constants (ldc "...") with their values.
    pub fn string_constants(&self) -> Vec<(u16, String)> {
        self.cp
            .iter()
            .enumerate()
            .filter_map(|(i, e)| match e {
                Cp::String(u) => Some((i as u16, self.utf8(*u))),
                _ => None,
            })
            .collect()
    }

    /// Points a String constant at a new Utf8 value without touching other users of the old Utf8.
    pub fn set_string_constant(&mut self, idx: u16, value: &str) -> Result<()> {
        let u = self.add_utf8(value)?;
        self.cp[idx as usize] = Cp::String(u);
        Ok(())
    }

    pub fn has_field(&self, name: &str, desc: &str) -> bool {
        self.fields.iter().any(|f| self.utf8(f.name) == name && self.utf8(f.desc) == desc)
    }

    pub fn method_index(&self, name: &str, desc: &str) -> Option<usize> {
        self.methods.iter().position(|m| self.utf8(m.name) == name && self.utf8(m.desc) == desc)
    }

    fn code_attr_pos(&self, m: usize) -> Option<usize> {
        self.methods[m].attrs.iter().position(|a| self.utf8(a.name) == "Code")
    }

    pub fn code(&self, m: usize) -> Result<Option<Code>> {
        let Some(ai) = self.code_attr_pos(m) else { return Ok(None) };
        let data = &self.methods[m].attrs[ai].data;
        let mut r = Reader { d: data, p: 0 };
        let max_stack = r.u16()?;
        let max_locals = r.u16()?;
        let len = r.u32()? as usize;
        let code = r.bytes(len)?.to_vec();
        let ne = r.u16()? as usize;
        let exceptions = r.bytes(ne * 8)?.to_vec();
        let attrs = r.attrs()?;
        Ok(Some(Code { max_stack, max_locals, code, exceptions, attrs }))
    }

    pub fn set_code(&mut self, m: usize, c: &Code) -> Result<()> {
        let ai = self.code_attr_pos(m).context("method has no Code attribute")?;
        let mut w = Writer::default();
        w.u16(c.max_stack);
        w.u16(c.max_locals);
        w.u32(c.code.len() as u32);
        w.0.extend_from_slice(&c.code);
        w.u16((c.exceptions.len() / 8) as u16);
        w.0.extend_from_slice(&c.exceptions);
        w.attrs(&c.attrs);
        self.methods[m].attrs[ai].data = w.0;
        Ok(())
    }

    /// Replaces a method body with straight-line code (no branches, no handlers),
    /// so no StackMapTable / debug attributes are required.
    pub fn replace_body(&mut self, m: usize, max_stack: u16, code: Vec<u8>) -> Result<()> {
        let old = self.code(m)?.context("method has no body")?;
        let new = Code { max_stack, max_locals: old.max_locals, code, exceptions: vec![], attrs: vec![] };
        self.set_code(m, &new)
    }
}

/// Iterates over instructions, yielding (pc, opcode, length).
pub fn instructions(code: &[u8]) -> Result<Vec<(usize, u8, usize)>> {
    let rd = |p: usize| -> Result<i32> {
        let b = code.get(p..p + 4).context("truncated switch")?;
        Ok(i32::from_be_bytes([b[0], b[1], b[2], b[3]]))
    };
    let mut out = Vec::new();
    let mut pc = 0;
    while pc < code.len() {
        let op = code[pc];
        let len = match op {
            0x10 | 0x12 | 0x15..=0x19 | 0x36..=0x3A | 0xA9 | 0xBC => 2,
            0x11 | 0x13 | 0x14 | 0x84 | 0x99..=0xA8 | 0xB2..=0xB8 | 0xBB | 0xBD | 0xC0 | 0xC1 | 0xC6 | 0xC7 => 3,
            0xC5 => 4,
            0xB9 | 0xBA | 0xC8 | 0xC9 => 5,
            0xC4 => {
                if code.get(pc + 1) == Some(&0x84) { 6 } else { 4 }
            }
            0xAA => {
                let base = pc + 1 + (3 - pc % 4);
                let (lo, hi) = (rd(base + 4)?, rd(base + 8)?);
                base - pc + 12 + ((hi - lo + 1) as usize) * 4
            }
            0xAB => {
                let base = pc + 1 + (3 - pc % 4);
                let n = rd(base + 4)? as usize;
                base - pc + 8 + n * 8
            }
            _ => 1,
        };
        out.push((pc, op, len));
        pc += len;
    }
    if pc != code.len() {
        bail!("malformed bytecode");
    }
    Ok(out)
}
