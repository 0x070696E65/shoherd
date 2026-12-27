//! ほかのプログラムを動かすための端末。

use std::fs::File;
use std::io;

use rustix::fs::{Mode, OFlags, open};
use rustix::io::{FdFlags, fcntl_setfd};
use rustix::pty::{OpenptFlags, grantpt, openpt, ptsname, unlockpt};

/// こちらで読み書きする口と、プログラムに渡す端末。
pub fn open_terminal() -> io::Result<(File, File)> {
    let own = openpt(OpenptFlags::RDWR | OpenptFlags::NOCTTY)?;
    fcntl_setfd(&own, FdFlags::CLOEXEC)?;
    grantpt(&own)?;
    unlockpt(&own)?;
    let flags = OFlags::RDWR | OFlags::NOCTTY | OFlags::CLOEXEC;
    let terminal = open(ptsname(&own, Vec::new())?, flags, Mode::empty())?;
    Ok((own.into(), terminal.into()))
}
