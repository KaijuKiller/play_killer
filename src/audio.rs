//! Sound control for the in-game menu, through `pactl` (PulseAudio, and
//! PipeWire through pipewire-pulse, which every desktop with PipeWire runs).

use anyhow::{anyhow, bail, Context, Result};
use std::process::Command;

/// A speaker/headphone output (sink) or microphone input (source).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Device {
    pub name: String,
    pub desc: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Audio {
    /// The default output's volume, in percent.
    pub volume: u32,
    pub muted: bool,
    pub outputs: Vec<Device>,
    pub output: Option<String>,
    pub inputs: Vec<Device>,
    pub input: Option<String>,
}

/// Highest volume the menu goes to (PulseAudio allows more, but it distorts).
pub const MAX_VOLUME: u32 = 150;

pub fn available() -> bool {
    crate::runners::which("pactl").is_some()
}

fn pactl(args: &[&str]) -> Result<String> {
    let out = Command::new("pactl")
        .args(args)
        .env("LC_ALL", "C")
        .output()
        .context("running pactl (install pulseaudio-utils / libpulse)")?;
    if !out.status.success() {
        bail!(
            "pactl {}: {}",
            args.join(" "),
            String::from_utf8_lossy(&out.stderr).trim()
        );
    }
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}

/// Devices in `pactl list sinks|sources` output (monitors of outputs left out).
pub fn parse_devices(text: &str) -> Vec<Device> {
    let mut v = Vec::new();
    let mut name: Option<String> = None;
    for line in text.lines() {
        let l = line.trim();
        if l.starts_with("Sink #") || l.starts_with("Source #") {
            name = None;
        } else if let Some(n) = l.strip_prefix("Name: ") {
            name = Some(n.to_string());
        } else if let Some(d) = l.strip_prefix("Description: ") {
            if let Some(n) = name.take() {
                if !n.ends_with(".monitor") {
                    v.push(Device {
                        name: n,
                        desc: d.to_string(),
                    });
                }
            }
        }
    }
    v
}

/// The first percentage in `pactl get-sink-volume` output.
pub fn parse_volume(text: &str) -> Option<u32> {
    text.split('%')
        .next()?
        .rsplit(' ')
        .next()?
        .trim()
        .parse()
        .ok()
}

pub fn read() -> Result<Audio> {
    let volume = parse_volume(&pactl(&["get-sink-volume", "@DEFAULT_SINK@"])?)
        .ok_or_else(|| anyhow!("couldn't read the volume"))?;
    let muted = pactl(&["get-sink-mute", "@DEFAULT_SINK@"])?.contains("yes");
    let line = |s: String| Some(s.trim().to_string()).filter(|s| !s.is_empty());
    Ok(Audio {
        volume,
        muted,
        outputs: parse_devices(&pactl(&["list", "sinks"])?),
        output: pactl(&["get-default-sink"]).ok().and_then(line),
        inputs: parse_devices(&pactl(&["list", "sources"])?),
        input: pactl(&["get-default-source"]).ok().and_then(line),
    })
}

/// Changes the output volume by `delta` percent, between 0 and `MAX_VOLUME`. Returns the new one.
pub fn change_volume(delta: i32) -> Result<u32> {
    let now = parse_volume(&pactl(&["get-sink-volume", "@DEFAULT_SINK@"])?).unwrap_or(0) as i32;
    let v = (now + delta).clamp(0, MAX_VOLUME as i32) as u32;
    pactl(&["set-sink-volume", "@DEFAULT_SINK@", &format!("{v}%")])?;
    if delta > 0 {
        let _ = pactl(&["set-sink-mute", "@DEFAULT_SINK@", "0"]);
    }
    Ok(v)
}

pub fn toggle_mute() -> Result<bool> {
    pactl(&["set-sink-mute", "@DEFAULT_SINK@", "toggle"])?;
    Ok(pactl(&["get-sink-mute", "@DEFAULT_SINK@"])?.contains("yes"))
}

/// Makes `name` the default output and moves what's playing to it (PipeWire does that by
/// itself; PulseAudio doesn't).
pub fn set_output(name: &str) -> Result<()> {
    pactl(&["set-default-sink", name])?;
    for id in short_ids(&pactl(&["list", "short", "sink-inputs"]).unwrap_or_default()) {
        let _ = pactl(&["move-sink-input", &id, name]);
    }
    Ok(())
}

pub fn set_input(name: &str) -> Result<()> {
    pactl(&["set-default-source", name])?;
    for id in short_ids(&pactl(&["list", "short", "source-outputs"]).unwrap_or_default()) {
        let _ = pactl(&["move-source-output", &id, name]);
    }
    Ok(())
}

fn short_ids(text: &str) -> Vec<String> {
    text.lines()
        .filter_map(|l| l.split_whitespace().next())
        .filter(|id| id.chars().all(|c| c.is_ascii_digit()))
        .map(String::from)
        .collect()
}

/// The device after (or before) `current` in `list`, wrapping around.
pub fn cycle<'a>(list: &'a [Device], current: Option<&str>, fwd: bool) -> Option<&'a Device> {
    if list.is_empty() {
        return None;
    }
    let n = list.len();
    let i = current
        .and_then(|c| list.iter().position(|d| d.name == c))
        .map(|i| if fwd { (i + 1) % n } else { (i + n - 1) % n })
        .unwrap_or(0);
    list.get(i)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_pactl() {
        let sinks = "Sink #47\n\tState: RUNNING\n\tName: alsa_output.pci.analog-stereo\n\tDescription: Built-in Audio Analog Stereo\n\tDriver: PipeWire\n\nSink #63\n\tName: bluez_output.AA_BB.1\n\tDescription: WH-1000XM4\n";
        let d = parse_devices(sinks);
        assert_eq!(d.len(), 2);
        assert_eq!(d[1].desc, "WH-1000XM4");
        let sources = "Source #48\n\tName: alsa_output.pci.analog-stereo.monitor\n\tDescription: Monitor of Built-in\nSource #49\n\tName: alsa_input.usb-mic\n\tDescription: USB Mic\n";
        let s = parse_devices(sources);
        assert_eq!(
            s,
            vec![Device {
                name: "alsa_input.usb-mic".into(),
                desc: "USB Mic".into()
            }]
        );
        assert_eq!(
            parse_volume("Volume: front-left: 32768 /  50% / -18.06 dB,   front-right: 32768 /  50% / -18.06 dB\n        balance 0.00\n"),
            Some(50)
        );
        assert_eq!(parse_volume("nothing"), None);
        assert_eq!(
            cycle(&d, Some("alsa_output.pci.analog-stereo"), true)
                .unwrap()
                .desc,
            "WH-1000XM4"
        );
        assert_eq!(
            cycle(&d, Some("bluez_output.AA_BB.1"), true).unwrap().desc,
            "Built-in Audio Analog Stereo"
        );
        assert_eq!(
            cycle(&d, None, false).unwrap().desc,
            "Built-in Audio Analog Stereo"
        );
        assert_eq!(short_ids("12\tprotocol-native.c\t3\n13\tx\n"), ["12", "13"]);
    }
}
