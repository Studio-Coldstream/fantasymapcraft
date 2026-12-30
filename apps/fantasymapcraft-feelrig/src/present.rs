//! `--present-mode` and its check against what the window's surface offers.
//!
//! **The default** follows spike S-pen (Phase 2 §4): on native Wayland, `fifo` (egui's update runs
//! about a millisecond before submit there, and every surface offers it; Wayland surfaces offer
//! only `mailbox` and `fifo`, and `mailbox` stayed at 60 Hz in the spike); elsewhere (X11, Windows,
//! macOS) `auto-no-vsync`, which wgpu resolves to the lowest-latency mode the surface offers
//! (`immediate`, then `mailbox`, then `fifo`), with the rig's frame cap.
//!
//! **The check.** eframe configures the surface when the window opens; a mode the surface does not
//! offer fails there, and wgpu's error names the modes it does offer. The rig refuses with that
//! list ([`refusal`]); it never swaps the mode silently. `auto-no-vsync` is always offered (wgpu
//! picks from the list).

/// A present mode the flag can name.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PresentChoice {
    AutoNoVsync,
    Mailbox,
    Fifo,
    Immediate,
}

impl PresentChoice {
    pub const ALL: [PresentChoice; 4] = [PresentChoice::AutoNoVsync, PresentChoice::Mailbox, PresentChoice::Fifo, PresentChoice::Immediate];

    pub fn parse(s: &str) -> Result<PresentChoice, String> {
        PresentChoice::ALL.into_iter().find(|c| c.name() == s).ok_or_else(|| {
            let names: Vec<&str> = PresentChoice::ALL.iter().map(|c| c.name()).collect();
            format!("--present-mode {s} is not one of {}", names.join(", "))
        })
    }

    pub fn name(self) -> &'static str {
        match self {
            PresentChoice::AutoNoVsync => "auto-no-vsync",
            PresentChoice::Mailbox => "mailbox",
            PresentChoice::Fifo => "fifo",
            PresentChoice::Immediate => "immediate",
        }
    }

    pub fn wgpu(self) -> wgpu::PresentMode {
        match self {
            PresentChoice::AutoNoVsync => wgpu::PresentMode::AutoNoVsync,
            PresentChoice::Mailbox => wgpu::PresentMode::Mailbox,
            PresentChoice::Fifo => wgpu::PresentMode::Fifo,
            PresentChoice::Immediate => wgpu::PresentMode::Immediate,
        }
    }

    /// The default for a window on native Wayland (`wayland`) or elsewhere.
    pub fn default_for(wayland: bool) -> PresentChoice {
        if wayland { PresentChoice::Fifo } else { PresentChoice::AutoNoVsync }
    }

    /// Whether the mode paces frames itself (vsync): no frame cap is needed.
    pub fn vsynced(self) -> bool {
        matches!(self, PresentChoice::Fifo)
    }
}

/// The modes a surface offers, as `wgpu::PresentMode`'s names, from a configuration error's text
/// ("… is not in the list of supported present modes: [Fifo, Mailbox]"); `None` when the text is
/// not that error.
pub fn offered_from_error(text: &str) -> Option<Vec<String>> {
    let at = text.find("supported present modes")?;
    let rest = text.get(at..)?;
    let open = rest.find('[')?;
    let close = rest.find(']')?;
    let list = rest.get(open + 1..close)?;
    Some(list.split(',').map(|s| s.trim().to_owned()).filter(|s| !s.is_empty()).collect())
}

fn flag_name(wgpu_name: &str) -> String {
    match wgpu_name {
        "AutoNoVsync" => "auto-no-vsync".into(),
        "AutoVsync" => "auto-vsync".into(),
        other => other.to_ascii_lowercase(),
    }
}

/// Whether `requested` is offered by a surface offering `offered` (wgpu's names); the refusal names
/// the offered modes as the flag spells them.
pub fn check(requested: PresentChoice, offered: &[String]) -> Result<(), String> {
    if requested == PresentChoice::AutoNoVsync || offered.iter().any(|o| flag_name(o) == requested.name()) {
        return Ok(());
    }
    Err(refusal(requested, offered))
}

/// The refusal of `requested` when the surface offers `offered`.
pub fn refusal(requested: PresentChoice, offered: &[String]) -> String {
    let mut names: Vec<String> = offered.iter().map(|o| flag_name(o)).collect();
    names.push("auto-no-vsync".into());
    format!("--present-mode {} is not offered by this window's surface; it offers: {}", requested.name(), names.join(", "))
}
