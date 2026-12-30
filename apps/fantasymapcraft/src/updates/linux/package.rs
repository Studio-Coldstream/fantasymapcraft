//! The `.deb`, which only root installs.
//!
//! **What root gets.** The package lies in a folder of the person's, where whatever runs as they do can change it, also while the system asks for the
//! password. So root is given no path, and no more bytes than were summed: this program sends them, root copies them into a folder that it has just made and
//! nobody else can write in, sums the copy, and installs that. The script is this program's own text; the checksum, the version and the length are its
//! arguments, never part of it. That the dialog asks for this and nothing else no program can promise to a person whose account runs somebody else's.
//!
//! **Until root has the word, nothing is changed.** Root copies and looks, says `ready`, and installs only once this program has said `go`. A program that is
//! closed, stopped or killed before that says nothing, and root ends. From `go` on the installation is root's: it needs this program no more, and is never
//! broken off from here.
//!
//! **What root holds it to**: the length and the sum; that it is this program's package, of that version, and newer than what is installed at that moment;
//! room for the copy and for all that is in it, wherever the package writes; and that nothing else would have to change with it. That last is asked of apt,
//! which only looks. **What installs is `dpkg`, given this one file**: it puts in place that package and no other, whatever became of the system since apt
//! looked, and refuses an older one under its own lock. If something it needs went away in that moment it stops halfway, and that is told.
//!
//! **What was broken off** is mended by the one line [`fantasymapcraft_ui_egui::MENDS`]: the copy that root summed stays in its folder then, as `apt-get -f`
//! has no package to go on with once dpkg was cut off while it unpacked. It gets that name only after it was summed.
//!
//! **What this does not hold**: another program may fill the disk meanwhile; and what dpkg does for other packages as it ends (their triggers: menus, icons)
//! is theirs, and written into the room that is left.

use std::fs::File;
use std::io::{BufRead, BufReader, Read, Write};
use std::process::{Child, Stdio};
use std::sync::mpsc::{RecvTimeoutError, channel};
use std::time::Duration;

use craft_update::version::{self, Version};
use craft_update::{Stop, process};

use super::gate::Gate;

pub const PKEXEC: &str = "/usr/bin/pkexec";
/// How long the window waits for the system's installer before it may be closed all the same.
const PATIENCE: Duration = Duration::from_secs(180);

/// What root does. `$1`: the package's SHA-256, `$2`: its version, `$3`: its length; the package is the standard input, and after it the word to go on. The
/// numbers it ends with are read in [`ended`]. `dpkg` keeps the lock (9) too, should this end before it.
pub const SCRIPT: &str = r#"set -u
PATH=/usr/sbin:/usr/bin:/sbin:/bin
LC_ALL=C
DEBIAN_FRONTEND=noninteractive
export PATH LC_ALL DEBIAN_FRONTEND
most=536870912
left=262144
dir=/var/cache/fantasymapcraft-update
deb=$dir/package.deb
free() { df -Pk "$1" | tail -n 1 | tr -s ' ' | cut -d ' ' -f 4; }
state() { dpkg-query -W -f '${db:Status-Status} ${Version}' fantasymapcraft; }
clean() { rm -f "$deb" "$dir/coming" "$dir/plan" "$dir/log"; rmdir "$dir" 2>/dev/null; }
cd /
umask 077
trap '' HUP INT TERM PIPE
case $3 in '' | *[!0-9]*) exit 91 ;; esac
[ "${#3}" -le 9 ] && [ "$3" -gt 0 ] && [ "$3" -le "$most" ] || exit 91
exec 9>/run/fantasymapcraft-update.lock
flock -n 9 || exit 99
have=$(state) || exit 92
case $have in
  'installed '*) ;;
  *) [ -s "$deb" ] && exit 96; exit 92 ;;
esac
dpkg --compare-versions "$2" gt "${have#installed }" || exit 93
clean
[ "$(free /var/cache)" -ge $(($3 / 1024 + left)) ] || exit 90
trap clean EXIT
mkdir -p "$dir" && chmod 700 "$dir" || exit 94
head -c "$3" >"$dir/coming" || exit 94
[ "$(wc -c <"$dir/coming")" -eq "$3" ] || exit 91
[ "$(sha256sum <"$dir/coming")" = "$1  -" ] || exit 91
sync "$dir/coming" && mv "$dir/coming" "$deb" || exit 94
# The line that mends a broken-off installation names this file: after a power cut too, so its name is kept before dpkg begins.
sync "$dir" /var/cache || sync || exit 94
[ "$(dpkg-deb -f "$deb" Package)" = fantasymapcraft ] || exit 91
[ "$(dpkg-deb -f "$deb" Version)" = "$2" ] || exit 91
need=$(dpkg-deb --fsys-tarfile "$deb" | wc -c)
[ "$need" -gt 0 ] && [ "$need" -le 2147483648 ] || exit 91
for at in /usr /usr/bin /usr/share /var/lib/dpkg; do
  [ "$(free "$at")" -ge $((need / 1024 + left)) ] || exit 90
done
apt-get -s -y --no-remove --no-install-recommends install "$deb" </dev/null 9>&- >"$dir/plan" 2>&1 || exit 97
changes=$(grep -E '^(Inst|Conf|Remv|Purg) ' "$dir/plan" | cut -d ' ' -f 2 | sort -u)
[ "$changes" = fantasymapcraft ] || exit 97
echo ready
read -r word && [ "$word" = go ] || exit 98
tries=0
while
  dpkg --refuse-downgrade -i "$deb" </dev/null >"$dir/log" 2>&1
  how=$?
  [ "$how" -eq 2 ] && head -n 1 "$dir/log" | grep -q 'lock.* locked by '
do
  [ "$tries" -lt 60 ] || exit 95
  tries=$((tries + 1))
  sleep 1
done
if [ "$how" -eq 0 ]; then
  case $(state) in "installed $2") exit 0 ;; 'installed '*) exit 93 ;; esac
fi
trap - EXIT
tail -n 3 "$dir/log"
exit 96"#;

/// How the installation ended.
#[derive(Debug, PartialEq, Eq)]
pub enum Ended {
    Installed,
    /// What is installed is not older any more.
    There,
    /// The password was not given, or this person may not.
    Refused,
    /// The person gave it up before anything was changed.
    Stopped,
    /// What root got is not the package that was signed.
    Another,
    NoRoom,
    /// Other packages would have to change with this one.
    Others,
    /// Root is at it already, for another window or one that was closed meanwhile.
    Elsewhere,
    /// Nothing was changed, and why.
    Failed(String),
    /// It was begun, now or before, and did not come to its end.
    Halfway(String),
}

/// The version that is installed, by the package database.
pub fn installed() -> Option<Version> {
    let said = process::run("/usr/bin/dpkg-query", &["-W", "-f=${db:Status-Status} ${Version}", "fantasymapcraft"], Duration::from_secs(10)).ok()?;
    version::parse(said.trim().strip_prefix("installed ")?.split('~').next()?)
}

/// The package root is to install.
pub struct Package<'a> {
    pub file: File,
    /// How long it was when it was summed, and its sum.
    pub length: u64,
    pub sum: &'a str,
    pub version: &'a str,
}

/// Has root install `package`. `begins` is called once root has all it needs and is told to go on: from then on nothing here can stop it.
pub fn install(pkexec: &str, script: &str, package: Package<'_>, gate: &Gate, stop: &Stop, begins: &dyn Fn()) -> Ended {
    let mut asks = process::command(pkexec);
    asks.args(["/bin/sh", "-c", script, "sh", package.sum, package.version, &package.length.to_string()]);
    let mut child = match asks.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn() {
        Ok(child) => child,
        Err(e) => return Ended::Failed(format!("the system could not be asked for permission: {e}")),
    };
    let (Some(mut stdin), Some(stdout)) = (child.stdin.take(), child.stdout.take()) else {
        return Ended::Failed("the system could not be spoken to".to_owned());
    };
    let (said, says) = channel();
    let reads = std::thread::Builder::new().name("root says".into()).spawn(move || {
        for line in BufReader::new(stdout.take(64 << 10)).lines().map_while(Result::ok) {
            // Nobody listens once this was given up.
            let _ = said.send(line);
        }
    });
    // Root reads only once the password is given, so this may wait as long as that does.
    let (sent, sends) = channel();
    let writes = std::thread::Builder::new().name("the package to root".into()).spawn(move || {
        let done = std::io::copy(&mut package.file.take(package.length), &mut stdin);
        let done = done.and_then(|written| if written == package.length { Ok(stdin) } else { Err(std::io::Error::from(std::io::ErrorKind::UnexpectedEof)) });
        let _ = sent.send(done);
    });
    if reads.is_err() || writes.is_err() {
        return give_up(child, "no thread could be started");
    }
    loop {
        match says.recv_timeout(Duration::from_millis(100)) {
            Ok(line) if line == "ready" => break,
            Ok(_) => {}
            Err(RecvTimeoutError::Timeout) if stop.check().is_ok() => {}
            Err(RecvTimeoutError::Timeout) => {
                give_up(child, "");
                return Ended::Stopped;
            }
            // Root has ended without that word.
            Err(RecvTimeoutError::Disconnected) => return ended(child, None),
        }
    }
    let Ok(Ok(mut stdin)) = sends.recv() else { return give_up(child, "the package did not reach the system's installer") };
    let Ok(_installing) = gate.enter(stop, Some(PATIENCE)) else {
        drop(stdin);
        // EOF tells an authorized helper to leave through its cleanup trap, without killing it mid-cleanup.
        let _ = std::thread::Builder::new().name("root ends".into()).spawn(move || child.wait());
        return Ended::Stopped;
    };
    begins();
    let told = stdin.write_all(b"go\n");
    drop(stdin);
    if told.is_err() {
        // It never heard the word.
        return give_up(child, "the system's installer went away");
    }
    let last: Vec<String> = says.iter().take(8).collect();
    ended(child, Some(&last))
}

/// Ends the question for the password, if it is still that: root's own work is not this program's to end, but without a word from here it changes nothing.
fn give_up(mut child: Child, why: &str) -> Ended {
    let _ = child.kill();
    // Waited for beside, as it may be root's for a moment longer.
    let _ = std::thread::Builder::new().name("root ends".into()).spawn(move || child.wait());
    Ended::Failed(why.to_owned())
}

/// How root's work came out; `last`: what it said after it had the word to go on, if it had.
fn ended(mut child: Child, last: Option<&[String]>) -> Ended {
    let status = child.wait().map_err(|e| e.to_string());
    let how = status.as_ref().map_or_else(Clone::clone, ToString::to_string);
    let said = || format!("{} ({how})", last.unwrap_or_default().join(" ")).trim().to_owned();
    match (status.ok().and_then(|status| status.code()), last) {
        (Some(0), Some(_)) => Ended::Installed,
        // Somebody else installed a newer one, before root looked or since.
        (Some(93), _) => Ended::There,
        (Some(95), Some(_)) => Ended::Failed("the system was installing something else for all of a minute".to_owned()),
        // It was at it, and nobody knows how far; or root found it so.
        (_, Some(_)) | (Some(96), None) => Ended::Halfway(said()),
        (Some(90), None) => Ended::NoRoom,
        (Some(91), None) => Ended::Another,
        (Some(92), None) => Ended::Failed("the package of FantasyMapCraft is not installed, or not wholly".to_owned()),
        (Some(97), None) => Ended::Others,
        (Some(99), None) => Ended::Elsewhere,
        // pkexec's own: the question was closed, or answered by somebody who may not, or could not be asked.
        (Some(126 | 127), None) => Ended::Refused,
        (_, None) => Ended::Failed(said()),
    }
}
