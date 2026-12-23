//! Finding other devices: a small UDP announcement everywhere it is allowed, plus DNS-SD (Bonjour).
#![cfg_attr(target_os = "ios", allow(unused_imports))]
use crate::{crypto, net::own_addrs, now, Core};
use anyhow::Result;
use serde::{Deserialize, Serialize};
use std::{
    net::{Ipv4Addr, SocketAddr, SocketAddrV4},
    sync::{atomic::Ordering, Arc},
    time::Duration,
};

pub const SERVICE: &str = "_hamsaye._tcp";
#[cfg(not(target_os = "ios"))]
const GROUP: Ipv4Addr = Ipv4Addr::new(239, 255, 77, 77);
#[cfg(not(target_os = "ios"))]
const UDP_PORT: u16 = 45918;

#[derive(Serialize, Deserialize)]
struct Beacon {
    m: String,
    d: String,
    p: u16,
    /// proves the sender knows the team key without revealing it; others ignore the beacon
    t: String,
    l: bool,
}

fn tag(core: &Core, dev: &str) -> String {
    crypto::hash_hex(&[b"beacon", &core.team_psk(), dev.as_bytes()])[..16].to_string()
}

fn seen(core: &Arc<Core>, ip: &str, b: &Beacon) -> bool {
    if b.m != "hmsy1" || b.d == core.my_dev() || b.d.len() != 64 {
        return false;
    }
    let addr = format!("{ip}:{}", b.p);
    if b.l {
        core.net.linkable.lock().insert(addr.clone(), now());
    } else {
        core.net.linkable.lock().remove(&addr);
    }
    if core.me.read().is_some() && b.t == tag(core, &b.d) && core.net.get(&b.d).is_none() {
        core.net.candidate(&addr, Some(&b.d), true);
        return true;
    }
    false
}

pub fn spawn(core: Arc<Core>) {
    #[cfg(not(target_os = "ios"))]
    tokio::spawn({
        let core = core.clone();
        async move {
            while !core.stopped.load(Ordering::Relaxed) {
                if let Err(e) = beacons(&core).await {
                    tracing::debug!("announcements: {e:#}");
                }
                tokio::time::sleep(Duration::from_secs(5)).await;
            }
        }
    });
    #[cfg(any(target_os = "ios", target_os = "macos"))]
    crate::discovery::apple::spawn(core);
    #[cfg(not(any(target_os = "ios", target_os = "macos")))]
    std::thread::spawn(move || {
        if let Err(e) = mdns(core) {
            tracing::debug!("dns-sd: {e:#}");
        }
    });
}

#[cfg(not(target_os = "ios"))]
async fn beacons(core: &Arc<Core>) -> Result<()> {
    use socket2::{Domain, Protocol, Socket, Type};
    let s = Socket::new(Domain::IPV4, Type::DGRAM, Some(Protocol::UDP))?;
    s.set_reuse_address(true)?;
    #[cfg(unix)]
    s.set_reuse_port(true)?;
    s.set_broadcast(true)?;
    s.set_multicast_loop_v4(true)?;
    s.set_multicast_ttl_v4(4)?;
    s.set_nonblocking(true)?;
    s.bind(&SocketAddr::from((Ipv4Addr::UNSPECIFIED, UDP_PORT)).into())?;
    let sock = tokio::net::UdpSocket::from_std(s.into())?;
    let mut buf = [0u8; 1024];
    let mut ifs: Vec<String> = vec![];
    let mut next = tokio::time::Instant::now();
    let mut soon = false;
    loop {
        if core.stopped.load(Ordering::Relaxed) {
            return Ok(());
        }
        tokio::select! {
            r = sock.recv_from(&mut buf) => {
                let Ok((n, from)) = r else { continue };
                if let Ok(b) = serde_json::from_slice::<Beacon>(&buf[..n]) {
                    if seen(core, &from.ip().to_string(), &b) && !soon {
                        // answer newcomers quickly instead of waiting for the next round
                        soon = true;
                        next = next.min(tokio::time::Instant::now() + Duration::from_millis(300));
                    }
                }
            }
            _ = tokio::time::sleep_until(next) => {
                soon = false;
                let cur = own_addrs();
                if cur != ifs {
                    for a in cur.iter().filter(|a| !ifs.contains(a)) {
                        let _ = sock.join_multicast_v4(GROUP, a.parse()?);
                    }
                    ifs = cur;
                }
                let dev = core.my_dev();
                if !dev.is_empty() {
                    let linking = core.is_linking();
                    let b = serde_json::to_vec(&Beacon { m: "hmsy1".into(), t: tag(core, &dev), d: dev, p: core.p2p_port.load(Ordering::Relaxed), l: linking })?;
                    for a in &ifs {
                        let _ = socket2::SockRef::from(&sock).set_multicast_if_v4(&a.parse()?);
                        let _ = sock.send_to(&b, SocketAddrV4::new(GROUP, UDP_PORT)).await;
                    }
                    let _ = sock.send_to(&b, SocketAddrV4::new(Ipv4Addr::BROADCAST, UDP_PORT)).await;
                    next = tokio::time::Instant::now() + Duration::from_secs(if linking { 2 } else { 6 });
                } else {
                    next = tokio::time::Instant::now() + Duration::from_secs(1);
                }
            }
        }
    }
}

#[allow(dead_code)]
fn txt(core: &Core) -> Vec<(String, String)> {
    let d = core.my_dev();
    vec![("t".into(), tag(core, &d)), ("d".into(), d), ("l".into(), (core.is_linking() as u8).to_string())]
}
#[allow(dead_code)]
fn from_txt(core: &Arc<Core>, ip: &str, port: u16, get: impl Fn(&str) -> Option<String>) {
    if let (Some(d), Some(t)) = (get("d"), get("t")) {
        seen(core, ip, &Beacon { m: "hmsy1".into(), d, p: port, t, l: get("l").as_deref() == Some("1") });
    }
}

#[cfg(not(any(target_os = "ios", target_os = "macos")))]
fn mdns(core: Arc<Core>) -> Result<()> {
    use mdns_sd::{ServiceDaemon, ServiceEvent, ServiceInfo};
    let d = ServiceDaemon::new()?;
    let ty = format!("{SERVICE}.local.");
    let rx = d.browse(&ty)?;
    let mut last: Option<(Vec<(String, String)>, u16)> = None;
    let mut name = String::new();
    while !core.stopped.load(Ordering::Relaxed) {
        let dev = core.my_dev();
        if !dev.is_empty() {
            let cur = (txt(&core), core.p2p_port.load(Ordering::Relaxed));
            if last.as_ref() != Some(&cur) {
                if !name.is_empty() {
                    let _ = d.unregister(&name);
                }
                let props: Vec<(&str, &str)> = cur.0.iter().map(|(a, b)| (a.as_str(), b.as_str())).collect();
                let info = ServiceInfo::new(&ty, &dev[..16], &format!("{}.local.", &dev[..16]), "", cur.1, props.as_slice())?.enable_addr_auto();
                name = info.get_fullname().to_string();
                d.register(info)?;
                last = Some(cur);
            }
        }
        if let Ok(ServiceEvent::ServiceResolved(i)) = rx.recv_timeout(Duration::from_secs(1)) {
            for ip in i.get_addresses().iter().filter(|a| a.is_ipv4()) {
                from_txt(&core, &ip.to_string(), i.get_port(), |k| i.get_property_val_str(k).map(String::from));
            }
        }
    }
    let _ = d.shutdown();
    Ok(())
}

/// Apple's own Bonjour. It needs only the local-network permission, not the restricted multicast entitlement.
#[cfg(any(target_os = "ios", target_os = "macos"))]
mod apple {
    use super::*;
    use std::{
        collections::HashMap,
        ffi::{c_char, c_int, c_void, CStr, CString},
        ptr::{null, null_mut},
    };

    type Ref = *mut c_void;
    type RegisterReply = extern "C" fn(Ref, u32, i32, *const c_char, *const c_char, *const c_char, *mut c_void);
    type BrowseReply = extern "C" fn(Ref, u32, u32, i32, *const c_char, *const c_char, *const c_char, *mut c_void);
    type ResolveReply = extern "C" fn(Ref, u32, u32, i32, *const c_char, *const c_char, u16, u16, *const u8, *mut c_void);
    type AddrReply = extern "C" fn(Ref, u32, u32, i32, *const c_char, *const libc_sockaddr, u32, *mut c_void);
    #[repr(C)]
    pub struct libc_sockaddr {
        len: u8,
        family: u8,
        port: u16,
        addr: [u8; 4],
    }
    #[repr(C)]
    struct PollFd {
        fd: c_int,
        events: i16,
        revents: i16,
    }
    extern "C" {
        fn DNSServiceRegister(r: *mut Ref, flags: u32, ifi: u32, name: *const c_char, ty: *const c_char, dom: *const c_char, host: *const c_char, port: u16, txtlen: u16, txt: *const u8, cb: Option<RegisterReply>, ctx: *mut c_void) -> i32;
        fn DNSServiceBrowse(r: *mut Ref, flags: u32, ifi: u32, ty: *const c_char, dom: *const c_char, cb: BrowseReply, ctx: *mut c_void) -> i32;
        fn DNSServiceResolve(r: *mut Ref, flags: u32, ifi: u32, name: *const c_char, ty: *const c_char, dom: *const c_char, cb: ResolveReply, ctx: *mut c_void) -> i32;
        fn DNSServiceGetAddrInfo(r: *mut Ref, flags: u32, ifi: u32, proto: u32, host: *const c_char, cb: AddrReply, ctx: *mut c_void) -> i32;
        fn DNSServiceProcessResult(r: Ref) -> i32;
        fn DNSServiceRefSockFD(r: Ref) -> c_int;
        fn DNSServiceRefDeallocate(r: Ref);
        fn poll(fds: *mut PollFd, n: u32, timeout: c_int) -> c_int;
    }

    #[derive(Default)]
    struct Found {
        list: Vec<(u32, String, String, String)>,
        host: Option<(String, u16, HashMap<String, String>)>,
        ips: Vec<String>,
    }
    unsafe fn text(p: *const c_char) -> String {
        if p.is_null() { String::new() } else { CStr::from_ptr(p).to_string_lossy().into_owned() }
    }
    extern "C" fn on_browse(_: Ref, flags: u32, ifi: u32, err: i32, name: *const c_char, ty: *const c_char, dom: *const c_char, ctx: *mut c_void) {
        if err == 0 && flags & 2 != 0 {
            unsafe { (*(ctx as *mut Found)).list.push((ifi, text(name), text(ty), text(dom))) }
        }
    }
    extern "C" fn on_resolve(_: Ref, _: u32, _: u32, err: i32, _: *const c_char, host: *const c_char, port: u16, len: u16, txt: *const u8, ctx: *mut c_void) {
        if err != 0 {
            return;
        }
        unsafe {
            let b = std::slice::from_raw_parts(txt, len as usize);
            let (mut m, mut i) = (HashMap::new(), 0);
            while i < b.len() {
                let l = b[i] as usize;
                let s = String::from_utf8_lossy(&b[i + 1..(i + 1 + l).min(b.len())]).into_owned();
                if let Some((k, v)) = s.split_once('=') {
                    m.insert(k.to_string(), v.to_string());
                }
                i += 1 + l;
            }
            (*(ctx as *mut Found)).host = Some((text(host), u16::from_be(port), m));
        }
    }
    extern "C" fn on_addr(_: Ref, _: u32, _: u32, err: i32, _: *const c_char, a: *const libc_sockaddr, _: u32, ctx: *mut c_void) {
        unsafe {
            if err == 0 && !a.is_null() && (*a).family == 2 {
                let b = (*a).addr;
                (*(ctx as *mut Found)).ips.push(format!("{}.{}.{}.{}", b[0], b[1], b[2], b[3]));
            }
        }
    }
    unsafe fn pump(r: Ref, ms: c_int) {
        let mut p = PollFd { fd: DNSServiceRefSockFD(r), events: 1, revents: 0 };
        if poll(&mut p, 1, ms) > 0 {
            DNSServiceProcessResult(r);
        }
    }

    pub fn spawn(core: Arc<Core>) {
        std::thread::spawn(move || unsafe {
            let ty = CString::new(SERVICE).unwrap();
            let (mut reg, mut br): (Ref, Ref) = (null_mut(), null_mut());
            let mut found = Box::<Found>::default();
            let mut last: Option<(Vec<(String, String)>, u16)> = None;
            let mut round = 0u32;
            while !core.stopped.load(Ordering::Relaxed) {
                if !core.my_dev().is_empty() {
                    let cur = (txt(&core), core.p2p_port.load(Ordering::Relaxed));
                    if last.as_ref() != Some(&cur) {
                        if !reg.is_null() {
                            DNSServiceRefDeallocate(reg);
                            reg = null_mut();
                        }
                        let mut rec = vec![];
                        for (k, v) in &cur.0 {
                            let s = format!("{k}={v}");
                            rec.push(s.len() as u8);
                            rec.extend_from_slice(s.as_bytes());
                        }
                        let name = CString::new(&core.my_dev()[..16]).unwrap();
                        if DNSServiceRegister(&mut reg, 0, 0, name.as_ptr(), ty.as_ptr(), null(), null(), cur.1.to_be(), rec.len() as u16, rec.as_ptr(), None, null_mut()) == 0 {
                            last = Some(cur);
                        }
                    }
                }
                // start over once a minute, which also picks up changed records and new networks
                if round % 60 == 0 && !br.is_null() {
                    DNSServiceRefDeallocate(br);
                    br = null_mut();
                }
                round += 1;
                if br.is_null() && DNSServiceBrowse(&mut br, 0, 0, ty.as_ptr(), null(), on_browse, &mut *found as *mut Found as *mut c_void) != 0 {
                    br = null_mut();
                    std::thread::sleep(Duration::from_secs(3));
                    continue;
                }
                pump(br, 1000);
                for (ifi, name, t, dom) in std::mem::take(&mut found.list) {
                    let (n, t, d) = (CString::new(name).unwrap_or_default(), CString::new(t).unwrap_or_default(), CString::new(dom).unwrap_or_default());
                    let mut one = Found::default();
                    let ctx = &mut one as *mut Found as *mut c_void;
                    let mut r: Ref = null_mut();
                    if DNSServiceResolve(&mut r, 0, ifi, n.as_ptr(), t.as_ptr(), d.as_ptr(), on_resolve, ctx) == 0 {
                        pump(r, 2000);
                        DNSServiceRefDeallocate(r);
                    }
                    let Some((host, port, props)) = one.host.take() else { continue };
                    let h = CString::new(host).unwrap_or_default();
                    let mut r: Ref = null_mut();
                    if DNSServiceGetAddrInfo(&mut r, 0, ifi, 1, h.as_ptr(), on_addr, ctx) == 0 {
                        pump(r, 2000);
                        DNSServiceRefDeallocate(r);
                    }
                    for ip in &one.ips {
                        from_txt(&core, ip, port, |k| props.get(k).cloned());
                    }
                }
            }
        });
    }
}
