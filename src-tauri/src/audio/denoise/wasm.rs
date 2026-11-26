use std::time::{Instant, SystemTime, UNIX_EPOCH};

use wasmtime::error::Context;
use wasmtime::{
    Caller, Func, Instance, Linker, Memory, Result, Store, Table, Val, bail, format_err,
};

use super::{BLOCK, MODULE};

const VERSION: &str = "1.0.0-beta2";
const MODE_NSNG: i32 = 12;

struct Host {
    memory: Option<Memory>,
    table: Option<Table>,
    start: Instant,
}

impl Default for Host {
    fn default() -> Self {
        Self {
            memory: None,
            table: None,
            start: Instant::now(),
        }
    }
}

fn mem<'a>(c: &'a mut Caller<'_, Host>) -> Result<&'a mut [u8]> {
    let m = c.data().memory.context("memory")?;
    Ok(m.data_mut(c))
}

fn cstr(data: &[u8], ptr: u32) -> String {
    let s = data.get(ptr as usize..).unwrap_or_default();
    let n = s.iter().position(|&b| b == 0).unwrap_or(0);
    String::from_utf8_lossy(&s[..n]).into_owned()
}

fn wall_ns() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_nanos()).unwrap_or(i64::MAX))
}

fn invoke_i32(c: &mut Caller<'_, Host>, idx: i32, args: &[Val], ret: bool) -> Result<i32> {
    let table = c.data().table.context("table")?;
    let f = table
        .get(&mut *c, u64::try_from(idx)?)
        .and_then(|r| r.as_func().flatten().copied())
        .ok_or_else(|| format_err!("空函数表项 {idx}"))?;
    let mut out = [Val::I32(0)];
    let res = if ret { &mut out[..] } else { &mut out[..0] };
    f.call(&mut *c, args, res)?;
    Ok(if ret { out[0].unwrap_i32() } else { 0 })
}

fn invoke_i64(c: &mut Caller<'_, Host>, idx: i32) -> Result<i64> {
    let table = c.data().table.context("table")?;
    let f = table
        .get(&mut *c, u64::try_from(idx)?)
        .and_then(|r| r.as_func().flatten().copied())
        .ok_or_else(|| format_err!("空函数表项 {idx}"))?;
    let mut out = [Val::I64(0)];
    f.call(&mut *c, &[], &mut out)?;
    Ok(out[0].unwrap_i64())
}

pub(super) fn checked_range(at: i32, len: usize) -> Result<std::ops::Range<usize>> {
    let p = usize::try_from(at).context("无效偏移")?;
    let end = p.checked_add(len).context("偏移溢出")?;
    Ok(p..end)
}

fn write_i32(d: &mut [u8], at: i32, value: i32) -> Result<()> {
    d.get_mut(checked_range(at, 4)?)
        .context("越界写入")?
        .copy_from_slice(&value.to_le_bytes());
    Ok(())
}

fn write_i64(d: &mut [u8], at: i32, value: i64) -> Result<()> {
    d.get_mut(checked_range(at, 8)?)
        .context("越界写入")?
        .copy_from_slice(&value.to_le_bytes());
    Ok(())
}

#[allow(clippy::too_many_lines, clippy::many_single_char_names)]
fn link(linker: &mut Linker<Host>) -> Result<()> {
    let m = "a";
    linker.func_wrap(
        m,
        "a",
        |_: Caller<'_, Host>, _: i32, _: i32, _: i32| -> Result<()> { bail!("cxa_throw") },
    )?;
    linker.func_wrap(m, "b", |_: Caller<'_, Host>, _: i32| -> i32 { 0 })?;
    linker.func_wrap(m, "c", |_: Caller<'_, Host>| -> i32 { 0 })?;
    linker.func_wrap(m, "d", |_: Caller<'_, Host>, _: i32| -> Result<()> {
        bail!("resume_exception")
    })?;
    linker.func_wrap(
        m,
        "e",
        |mut c: Caller<'_, Host>, f: i32, a: i32, b: i32| -> Result<i32> {
            invoke_i32(&mut c, f, &[Val::I32(a), Val::I32(b)], true)
        },
    )?;
    linker.func_wrap(
        m,
        "f",
        |mut c: Caller<'_, Host>, _fd: i32, iov: i32, cnt: i32, out: i32| -> Result<i32> {
            let d = mem(&mut c)?;
            let base = usize::try_from(iov).context("无效偏移")?;
            let mut total = 0u32;
            for k in 0..usize::try_from(cnt.max(0))? {
                let p = k
                    .checked_mul(8)
                    .and_then(|off| base.checked_add(off))
                    .and_then(|off| off.checked_add(4))
                    .context("偏移溢出")?;
                let end = p.checked_add(4).context("偏移溢出")?;
                let len = d.get(p..end).context("越界读取")?;
                total = total.wrapping_add(u32::from_le_bytes(len.try_into()?));
            }
            write_i32(d, out, total as i32)?;
            Ok(0)
        },
    )?;
    linker.func_wrap(
        m,
        "g",
        |mut c: Caller<'_, Host>, f: i32, a: i32, b: i32| -> Result<()> {
            invoke_i32(&mut c, f, &[Val::I32(a), Val::I32(b)], false).map(drop)
        },
    )?;
    linker.func_wrap(
        m,
        "h",
        |mut c: Caller<'_, Host>, f: i32, a: i32, b: i32, d: i32| -> Result<()> {
            invoke_i32(&mut c, f, &[Val::I32(a), Val::I32(b), Val::I32(d)], false).map(drop)
        },
    )?;
    linker.func_wrap(
        m,
        "i",
        |mut c: Caller<'_, Host>, clk: i32, _prec: i64, out: i32| -> Result<i32> {
            if !(0..=3).contains(&clk) {
                return Ok(28);
            }
            let ns = if clk == 0 {
                wall_ns()
            } else {
                i64::try_from(c.data().start.elapsed().as_nanos()).unwrap_or(i64::MAX)
            };
            write_i64(mem(&mut c)?, out, ns)?;
            Ok(0)
        },
    )?;
    linker.func_wrap(m, "j", |mut c: Caller<'_, Host>, f: i32| -> Result<i64> {
        invoke_i64(&mut c, f)
    })?;
    linker.func_wrap(m, "k", |mut c: Caller<'_, Host>, want: i32| -> i32 {
        let Some(memory) = c.data().memory else {
            return 0;
        };
        let cur = memory.data_size(&c) as u64;
        let want = u64::from(want as u32);
        if want <= cur {
            return 1;
        }
        i32::from(memory.grow(&mut c, (want - cur).div_ceil(65536)).is_ok())
    })?;
    linker.func_wrap(m, "l", |_: Caller<'_, Host>| -> Result<()> {
        bail!("abort")
    })?;
    linker.func_wrap(
        m,
        "m",
        |mut c: Caller<'_, Host>, level: i32, p: i32| -> Result<()> {
            if p != 0 && level >= 4 {
                log::debug!("降噪模块：{}", cstr(mem(&mut c)?, p as u32));
            }
            Ok(())
        },
    )?;
    linker.func_wrap(m, "n", |_: Caller<'_, Host>, _: i32, _: i32| {})?;
    linker.func_wrap(
        m,
        "o",
        |mut c: Caller<'_, Host>, f: i32, a: i32, b: i32, d: i32| -> Result<i32> {
            invoke_i32(&mut c, f, &[Val::I32(a), Val::I32(b), Val::I32(d)], true)
        },
    )?;
    linker.func_wrap(m, "p", |mut c: Caller<'_, Host>, f: i32| -> Result<()> {
        invoke_i32(&mut c, f, &[], false).map(drop)
    })?;
    linker.func_wrap(m, "q", |_: Caller<'_, Host>, _: i32| -> Result<i32> {
        bail!("cxa_begin_catch")
    })?;
    linker.func_wrap(
        m,
        "r",
        |mut c: Caller<'_, Host>, f: i32, a: i32| -> Result<i32> {
            invoke_i32(&mut c, f, &[Val::I32(a)], true)
        },
    )?;
    linker.func_wrap(
        m,
        "s",
        |_: Caller<'_, Host>, _: i32, _: i32, _: i32, _: i32| {},
    )?;
    Ok(())
}

pub struct Denoiser {
    store: Store<Host>,
    memory: Memory,
    inst: Instance,
    handle: i32,
    buf: i32,
    process: wasmtime::TypedFunc<(i32, i32, i32), ()>,
    ptr: usize,
}

impl Denoiser {
    fn func<P: wasmtime::WasmParams, R: wasmtime::WasmResults>(
        &mut self,
        name: &str,
    ) -> Result<wasmtime::TypedFunc<P, R>> {
        let f: Func = self
            .inst
            .get_func(&mut self.store, name)
            .with_context(|| format!("导出 {name}"))?;
        f.typed(&self.store)
    }

    #[allow(clippy::missing_errors_doc)]
    pub fn new() -> Result<Self> {
        let (engine, module) = MODULE.get().context("降噪模块未加载")?;
        let mut linker = Linker::new(engine);
        link(&mut linker)?;
        let mut store = Store::new(engine, Host::default());
        let inst = linker.instantiate(&mut store, module)?;
        let memory = inst.get_memory(&mut store, "t").context("memory")?;
        let table = inst.get_table(&mut store, "x").context("table")?;
        store.data_mut().memory = Some(memory);
        store.data_mut().table = Some(table);
        let process = inst
            .get_func(&mut store, "U")
            .context("导出 U")?
            .typed(&store)?;
        let mut d = Self {
            store,
            memory,
            inst,
            handle: 0,
            buf: 0,
            process,
            ptr: 0,
        };
        d.func::<(), ()>("u")?.call(&mut d.store, ())?;
        let v = d.func::<(), i32>("v")?.call(&mut d.store, ())?;
        let version = cstr(d.memory.data(&d.store), v as u32);
        if version != VERSION {
            bail!("降噪模块版本不符：{version}");
        }
        d.func::<i32, ()>("y")?.call(&mut d.store, 5)?;
        d.func::<(), ()>("z")?.call(&mut d.store, ())?;
        let params = d.func::<(), i32>("I")?.call(&mut d.store, ())?;
        if params <= 0 {
            bail!("降噪参数分配失败");
        }
        d.handle = d
            .func::<(i32, i32, i32, i32), i32>("N")?
            .call(&mut d.store, (48_000, 1, BLOCK as i32, params))?;
        d.func::<i32, ()>("M")?.call(&mut d.store, params)?;
        if d.handle <= 0 {
            bail!("降噪实例创建失败");
        }
        d.buf = d
            .func::<(i32, i32), i32>("B")?
            .call(&mut d.store, (1, BLOCK as i32))?;
        if d.buf <= 0 {
            bail!("降噪缓冲分配失败");
        }
        let h = d.handle;
        d.func::<(i32, i32), ()>("P")?
            .call(&mut d.store, (h, MODE_NSNG))?;
        let b = d.buf;
        let ptr = d.func::<(i32, i32), i32>("G")?.call(&mut d.store, (b, 0))?;
        if ptr <= 0 {
            bail!("降噪通道指针无效");
        }
        d.ptr = usize::try_from(ptr).context("无效通道偏移")?;
        let end = d.ptr.checked_add(BLOCK * 4).context("通道偏移溢出")?;
        if end > d.memory.data(&d.store).len() {
            bail!("降噪通道越界");
        }
        Ok(d)
    }

    #[cfg(test)]
    pub(super) fn debug_state(&mut self) -> Result<(i32, i32, i32, usize)> {
        let h = self.handle;
        let b = self.buf;
        let mode = self.func::<i32, i32>("O")?.call(&mut self.store, h)?;
        let level = self.func::<i32, i32>("Q")?.call(&mut self.store, h)?;
        let latency = self.func::<i32, i32>("S")?.call(&mut self.store, h)?;
        let ptr = self
            .func::<(i32, i32), i32>("G")?
            .call(&mut self.store, (b, 0))? as usize;
        Ok((mode, level, latency, ptr))
    }

    #[allow(clippy::missing_errors_doc)]
    pub fn process(&mut self, block: &mut [f32; BLOCK]) -> Result<()> {
        let ptr = self.ptr;
        let end = ptr.checked_add(BLOCK * 4).context("偏移溢出")?;
        let d = self.memory.data_mut(&mut self.store);
        let area = d.get_mut(ptr..end).context("越界写入")?;
        for (dst, s) in area.as_chunks_mut::<4>().0.iter_mut().zip(block.iter()) {
            dst.copy_from_slice(&s.to_le_bytes());
        }
        self.process
            .call(&mut self.store, (self.handle, self.buf, self.buf))?;
        let d = self.memory.data(&self.store);
        let area = d.get(ptr..end).context("越界读取")?;
        for (src, s) in area.as_chunks::<4>().0.iter().zip(block.iter_mut()) {
            *s = f32::from_le_bytes(*src);
        }
        Ok(())
    }
}
