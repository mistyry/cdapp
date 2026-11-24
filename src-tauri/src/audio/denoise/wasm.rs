use std::time::{SystemTime, UNIX_EPOCH};

use wasmtime::error::Context;
use wasmtime::{
    Caller, Extern, Func, Instance, Linker, Memory, Result, Store, Table, Val, bail, format_err,
};

use super::{BLOCK, LICENSE, MODULE};

const VERSION: &str = "2.0.0-beta4-license";

#[derive(Default)]
struct Host {
    memory: Option<Memory>,
    table: Option<Table>,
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

fn now_ms() -> f64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0.0, |d| d.as_secs_f64() * 1000.0)
}

fn invoke(c: &mut Caller<'_, Host>, idx: i32, args: &[Val], ret: bool) -> Result<i32> {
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

fn write_i32s(d: &mut [u8], at: i32, values: &[i32]) -> Result<()> {
    for (k, v) in values.iter().enumerate() {
        let p = at as usize + k * 4;
        d.get_mut(p..p + 4)
            .context("越界写入")?
            .copy_from_slice(&v.to_le_bytes());
    }
    Ok(())
}

pub(super) fn civil(days: i64) -> (i32, i32, i32) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as i32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as i32;
    let y = (yoe + era * 400) as i32 + i32::from(m <= 2);
    (y, m, d)
}

#[allow(clippy::too_many_lines, clippy::many_single_char_names)]
fn link(linker: &mut Linker<Host>) -> Result<()> {
    let m = "a";
    linker.func_wrap(
        m,
        "a",
        |_: Caller<'_, Host>, _: i32, _: i32, _: i32| -> Result<()> { bail!("cxa_throw") },
    )?;
    linker.func_wrap(m, "b", |_: Caller<'_, Host>| -> Result<()> {
        bail!("abort")
    })?;
    linker.func_wrap(m, "c", |_: Caller<'_, Host>, _: i32| -> i32 { 0 })?;
    linker.func_wrap(m, "d", |_: Caller<'_, Host>| -> i32 { 0 })?;
    linker.func_wrap(m, "e", |_: Caller<'_, Host>, _: i32| -> Result<()> {
        bail!("resume_exception")
    })?;
    linker.func_wrap(
        m,
        "f",
        |mut c: Caller<'_, Host>, f: i32, a: i32, b: i32| -> Result<i32> {
            invoke(&mut c, f, &[Val::I32(a), Val::I32(b)], true)
        },
    )?;
    linker.func_wrap(
        m,
        "g",
        |mut c: Caller<'_, Host>, _fd: i32, iov: i32, cnt: i32, out: i32| -> Result<i32> {
            let d = mem(&mut c)?;
            let mut total = 0u32;
            for k in 0..cnt.max(0) as usize {
                let p = iov as usize + k * 8 + 4;
                let len = d.get(p..p + 4).context("越界读取")?;
                total += u32::from_le_bytes(len.try_into()?);
            }
            write_i32s(d, out, &[total as i32])?;
            Ok(0)
        },
    )?;
    linker.func_wrap(m, "h", |_: Caller<'_, Host>| -> f64 { now_ms() })?;
    linker.func_wrap(
        m,
        "i",
        |mut c: Caller<'_, Host>, f: i32, a: i32, b: i32| -> Result<()> {
            invoke(&mut c, f, &[Val::I32(a), Val::I32(b)], false).map(drop)
        },
    )?;
    linker.func_wrap(
        m,
        "j",
        |mut c: Caller<'_, Host>, f: i32, a: i32, b: i32, d: i32| -> Result<()> {
            invoke(&mut c, f, &[Val::I32(a), Val::I32(b), Val::I32(d)], false).map(drop)
        },
    )?;
    linker.func_wrap(
        m,
        "k",
        |mut c: Caller<'_, Host>, f: i32, a: i32, b: i32, d: i32| -> Result<i32> {
            invoke(&mut c, f, &[Val::I32(a), Val::I32(b), Val::I32(d)], true)
        },
    )?;
    linker.func_wrap(m, "l", |_: Caller<'_, Host>| -> i32 { 1 })?;
    linker.func_wrap(
        m,
        "m",
        |mut c: Caller<'_, Host>, dst: i32, src: i32, n: i32| -> Result<()> {
            let d = mem(&mut c)?;
            let (s, n) = (src as usize, n as usize);
            if s + n > d.len() || dst as usize + n > d.len() {
                bail!("越界复制");
            }
            d.copy_within(s..s + n, dst as usize);
            Ok(())
        },
    )?;
    linker.func_wrap(
        m,
        "n",
        |mut c: Caller<'_, Host>, level: i32, p: i32| -> Result<()> {
            if p != 0 && level <= 1 {
                log::debug!("降噪模块：{}", cstr(mem(&mut c)?, p as u32));
            }
            Ok(())
        },
    )?;
    linker.func_wrap(m, "o", |_: Caller<'_, Host>, _: i32, _: i32| {})?;
    linker.func_wrap(m, "p", |mut c: Caller<'_, Host>, a: i32| -> Result<i32> {
        let f = c
            .get_export("na")
            .and_then(Extern::into_func)
            .context("na")?;
        f.typed::<i32, i32>(&c)?.call(&mut c, a)
    })?;
    linker.func_wrap(
        m,
        "q",
        |mut c: Caller<'_, Host>, lo: i32, hi: i32, tm: i32| -> Result<()> {
            let t = (i64::from(hi) << 32) | i64::from(lo as u32);
            let days = t.div_euclid(86400);
            let secs = t.rem_euclid(86400) as i32;
            let (y, mo, d) = civil(days);
            let leap = (y % 4 == 0 && y % 100 != 0) || y % 400 == 0;
            let cum = [0, 31, 59, 90, 120, 151, 181, 212, 243, 273, 304, 334];
            let yday = cum[(mo - 1) as usize] + d - 1 + i32::from(leap && mo > 2);
            let wday = (days + 4).rem_euclid(7) as i32;
            let f = [
                secs % 60,
                secs / 60 % 60,
                secs / 3600,
                d,
                mo - 1,
                y - 1900,
                wday,
                yday,
                0,
                0,
            ];
            write_i32s(mem(&mut c)?, tm, &f)
        },
    )?;
    linker.func_wrap(
        m,
        "r",
        |_: Caller<'_, Host>, _: i32, _: i32, _: i32, _: i32| {},
    )?;
    linker.func_wrap(m, "s", |mut c: Caller<'_, Host>, f: i32| -> Result<()> {
        invoke(&mut c, f, &[], false).map(drop)
    })?;
    linker.func_wrap(m, "t", |_: Caller<'_, Host>, _: i32| -> Result<i32> {
        bail!("cxa_begin_catch")
    })?;
    linker.func_wrap(
        m,
        "u",
        |mut c: Caller<'_, Host>, f: i32, a: i32| -> Result<i32> {
            invoke(&mut c, f, &[Val::I32(a)], true)
        },
    )?;
    linker.func_wrap(m, "v", |mut c: Caller<'_, Host>, want: i32| -> i32 {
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
    linker.func_wrap(
        m,
        "w",
        |mut c: Caller<'_, Host>, tz: i32, dst: i32, names: i32| -> Result<()> {
            let d = mem(&mut c)?;
            for p in [tz, dst, names, names + 4] {
                write_i32s(d, p, &[0])?;
            }
            Ok(())
        },
    )?;
    linker.func_wrap(m, "x", |_: Caller<'_, Host>, code: i32| -> Result<()> {
        bail!("exit({code})")
    })?;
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
        let cert = LICENSE
            .lock()
            .ok()
            .and_then(|l| l.clone())
            .context("没有降噪许可")?;
        let mut linker = Linker::new(engine);
        link(&mut linker)?;
        let mut store = Store::new(engine, Host::default());
        let inst = linker.instantiate(&mut store, module)?;
        let memory = inst.get_memory(&mut store, "y").context("memory")?;
        let table = inst.get_table(&mut store, "da").context("table")?;
        store.data_mut().memory = Some(memory);
        store.data_mut().table = Some(table);
        let process = inst
            .get_func(&mut store, "_")
            .context("导出 _")?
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
        d.func::<(), ()>("z")?.call(&mut d.store, ())?;
        let v = d.func::<(), i32>("A")?.call(&mut d.store, ())?;
        let version = cstr(d.memory.data(&d.store), v as u32);
        if version != VERSION {
            bail!("降噪模块版本不符：{version}");
        }
        d.func::<i32, ()>("C")?.call(&mut d.store, 3)?;
        d.func::<(), ()>("D")?.call(&mut d.store, ())?;
        let params = d.func::<(), i32>("O")?.call(&mut d.store, ())?;
        d.handle = d
            .func::<(i32, i32, i32, i32), i32>("T")?
            .call(&mut d.store, (48_000, 1, BLOCK as i32, params))?;
        d.func::<i32, ()>("S")?.call(&mut d.store, params)?;
        d.buf = d
            .func::<(i32, i32), i32>("H")?
            .call(&mut d.store, (1, BLOCK as i32))?;
        let status = d.set_license(cert.trim().as_bytes())?;
        if status != 0 {
            bail!("降噪许可无效：{status}");
        }
        let h = d.handle;
        d.func::<(i32, i32), ()>("Z")?.call(&mut d.store, (h, 1))?;
        let b = d.buf;
        d.ptr = d.func::<(i32, i32), i32>("M")?.call(&mut d.store, (b, 0))? as usize;
        Ok(d)
    }

    fn set_license(&mut self, text: &[u8]) -> Result<i32> {
        let p = self
            .func::<i32, i32>("ea")?
            .call(&mut self.store, text.len() as i32 + 1)?;
        let d = self.memory.data_mut(&mut self.store);
        let at = p as usize;
        let dst = d.get_mut(at..=at + text.len()).context("越界写入")?;
        dst[..text.len()].copy_from_slice(text);
        dst[text.len()] = 0;
        let s = self.func::<i32, i32>("G")?.call(&mut self.store, p)?;
        self.func::<i32, ()>("fa")?.call(&mut self.store, p)?;
        Ok(s)
    }

    #[allow(clippy::missing_errors_doc)]
    pub fn process(&mut self, block: &mut [f32; BLOCK]) -> Result<()> {
        let ptr = self.ptr;
        let d = self.memory.data_mut(&mut self.store);
        let area = d.get_mut(ptr..ptr + BLOCK * 4).context("越界写入")?;
        for (dst, s) in area.as_chunks_mut::<4>().0.iter_mut().zip(block.iter()) {
            dst.copy_from_slice(&s.to_le_bytes());
        }
        self.process
            .call(&mut self.store, (self.handle, self.buf, self.buf))?;
        let d = self.memory.data(&self.store);
        let area = d.get(ptr..ptr + BLOCK * 4).context("越界读取")?;
        for (src, s) in area.as_chunks::<4>().0.iter().zip(block.iter_mut()) {
            *s = f32::from_le_bytes(*src);
        }
        Ok(())
    }
}
