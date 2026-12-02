use super::*;
use std::path::PathBuf;
use std::time::Duration;

use crate::tools::stats::{StatsTool, volume_label};
use oryn_core::stats::{Snapshot, Volume};

const GIB: u64 = 1024 * 1024 * 1024;

fn snapshot(swap_total: u64, disks: Vec<Volume>) -> Snapshot {
    Snapshot {
        cpu: 12.0,
        cores: vec![10.0, 14.0],
        mem_used: 2 * GIB,
        mem_total: 8 * GIB,
        swap_used: swap_total / 2,
        swap_total,
        disks,
        uptime_secs: 3_700,
    }
}

fn sentinel() -> Snapshot {
    Snapshot {
        mem_used: 0,
        mem_total: 1,
        ..snapshot(0, Vec::new())
    }
}

fn open_stats(cx: &mut TestAppContext) -> (tempfile::TempDir, AnyWindowHandle, Entity<StatsTool>) {
    let (tmp, a, b) = dirs();
    let (window, ws) = open(cx, &a, &b);
    send(cx, window, crate::actions::ShowStats);
    let stats = cx.update(|cx| ws.read(cx).stats_tool()).unwrap();
    (tmp, window, stats)
}

fn set(cx: &mut TestAppContext, stats: &Entity<StatsTool>, s: Snapshot) {
    cx.update(|cx| stats.update(cx, |t, _| t.set_snapshot(s)));
}

fn advance(cx: &mut TestAppContext, by: Duration) {
    cx.executor().advance_clock(by);
    cx.run_until_parked();
}

fn is_sentinel(cx: &mut TestAppContext, stats: &Entity<StatsTool>) -> bool {
    cx.update(|cx| stats.read(cx).snapshot().is_some_and(|s| s.mem_total == 1))
}

fn refreshed(cx: &mut TestAppContext, stats: &Entity<StatsTool>) -> bool {
    cx.update(|cx| stats.read(cx).snapshot().is_some_and(|s| s.mem_total > 1))
}

#[gpui_kit::test]
fn stats_resamples_every_second_while_open(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, _window, stats) = open_stats(cx);
    set(cx, &stats, sentinel());
    advance(cx, Duration::from_secs(1));
    assert!(refreshed(cx, &stats));
    set(cx, &stats, sentinel());
    advance(cx, Duration::from_secs(1));
    assert!(refreshed(cx, &stats));
}

#[gpui_kit::test]
fn stats_tick_is_ignored_while_a_sample_is_in_flight(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, _window, stats) = open_stats(cx);
    set(cx, &stats, sentinel());
    let started = cx.update(|cx| stats.update(cx, |t, cx| t.tick_for_test(cx)));
    assert!(started);
    cx.update(|cx| stats.update(cx, |t, _| t.lose_sampler("taken by the sample")));
    let ignored = cx.update(|cx| stats.update(cx, |t, cx| t.tick_for_test(cx)));
    assert!(ignored, "a tick during a sample must report work in flight");
    cx.run_until_parked();
    assert!(refreshed(cx, &stats));
}

#[gpui_kit::test]
fn stats_stops_sampling_once_the_sampler_is_lost(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, _window, stats) = open_stats(cx);
    set(cx, &stats, sentinel());
    cx.update(|cx| stats.update(cx, |t, _| t.lose_sampler("no sensors")));
    let ticked = cx.update(|cx| stats.update(cx, |t, cx| t.tick_for_test(cx)));
    assert!(!ticked);
    advance(cx, Duration::from_secs(1));
    assert!(is_sentinel(cx, &stats));
}

#[gpui_kit::test]
fn memory_section_gains_a_swap_meter_when_swap_exists(cx: &mut TestAppContext) {
    let _serial = serial();
    let (_tmp, window, stats) = open_stats(cx);
    set(cx, &stats, snapshot(0, Vec::new()));
    let without = bounds_of(cx, window, "stats-memory").size.height;
    set(cx, &stats, snapshot(4 * GIB, Vec::new()));
    let with = bounds_of(cx, window, "stats-memory").size.height;
    assert!(with > without);
}

#[test]
fn removable_volumes_are_labelled_as_removable() {
    let usb = Volume {
        name: "USB".to_string(),
        mount: PathBuf::from("/Volumes/USB"),
        total: GIB,
        free: GIB / 2,
        removable: true,
        network: false,
    };
    assert_eq!(volume_label(&usb), "USB (removable)");
    let internal = Volume {
        name: "Macintosh HD".to_string(),
        removable: false,
        network: false,
        ..usb
    };
    assert_eq!(volume_label(&internal), "Macintosh HD");
}
