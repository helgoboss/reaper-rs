use crate::{Pan, Reaper, ReaperError, Track};

use crate::error::ReaperResult;
use TrackSendDirection::*;
use reaper_medium::{
    AutomationMode, EditMode, MediaTrack, ReaperString, ReaperVolumeValue, TrackSendAttributeKey,
    TrackSendCategory, TrackSendDirection, TrackSendRef, VolumeAndPan,
};
use std::fmt;

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct TrackRoute {
    direction: TrackSendDirection,
    track: Track,
    /// For send direction, the first indices are hardware outputs if there are any!
    index: u32,
}

impl TrackRoute {
    pub fn new(track: Track, direction: TrackSendDirection, index: u32) -> TrackRoute {
        TrackRoute {
            direction,
            track,
            index,
        }
    }

    pub fn direction(&self) -> TrackSendDirection {
        self.direction
    }

    pub fn is_available(&self) -> bool {
        if !self.track.is_available() {
            return false;
        }
        self.index_is_in_range_internal()
    }

    pub fn track(&self) -> &Track {
        &self.track
    }

    pub fn partner(&self) -> Option<TrackRoutePartner> {
        self.load_and_check_if_necessary_or_err().ok()?;
        let partner = match self.direction {
            Receive => {
                let partner_track = get_partner_track(&self.track, self.direction, self.index)?;
                TrackRoutePartner::Track(partner_track)
            }
            Send => {
                let hw_output_count = self.track.typed_send_count(SendPartnerType::HardwareOutput);
                if self.index < hw_output_count {
                    TrackRoutePartner::HardwareOutput(self.index)
                } else {
                    let track_send_index = self.index - hw_output_count;
                    let partner_track =
                        get_partner_track(&self.track, self.direction, track_send_index)?;
                    TrackRoutePartner::Track(partner_track)
                }
            }
        };
        Some(partner)
    }

    /// If this is a send, it counts both hardware output sends and track sends!
    pub fn index(&self) -> u32 {
        self.index
    }

    /// This index only counts track routes. Returns None if it's a hardware output send.
    pub fn track_route_index(&self) -> Option<u32> {
        match self.direction {
            Receive => Some(self.index),
            Send => {
                let hw_output_count = self.track.typed_send_count(SendPartnerType::HardwareOutput);
                if self.index < hw_output_count {
                    None
                } else {
                    let track_send_index = self.index - hw_output_count;
                    Some(track_send_index)
                }
            }
        }
    }

    pub fn volume(&self) -> ReaperResult<ReaperVolumeValue> {
        self.load_and_check_if_necessary_or_err()?;
        Ok(self.vol_pan()?.volume)
    }

    fn vol_pan(&self) -> ReaperResult<VolumeAndPan> {
        // It's important that we don't use GetTrackSendInfo_Value with D_VOL because it returns the
        // wrong value if an envelope is written.
        let vol_pan = match self.direction {
            Send => unsafe {
                Reaper::get()
                    .medium_reaper()
                    .get_track_send_ui_vol_pan(self.track().raw_unchecked(), self.index)?
            },
            Receive => unsafe {
                Reaper::get()
                    .medium_reaper()
                    .get_track_receive_ui_vol_pan(self.track().raw_unchecked(), self.index)?
            },
        };
        Ok(vol_pan)
    }

    pub fn set_volume(&self, volume: ReaperVolumeValue, edit_mode: EditMode) -> ReaperResult<()> {
        self.load_and_check_if_necessary_or_err()?;
        unsafe {
            Reaper::get().medium_reaper().set_track_send_ui_vol(
                self.track().raw_unchecked(),
                self.send_ref(),
                volume,
                edit_mode,
            )?;
        }
        Ok(())
    }

    fn category_with_index(&self) -> (TrackSendCategory, u32) {
        match self.direction {
            Receive => (TrackSendCategory::Receive, self.index),
            Send => {
                let hw_output_count = self.track.typed_send_count(SendPartnerType::HardwareOutput);
                if self.index < hw_output_count {
                    (TrackSendCategory::HardwareOutput, self.index)
                } else {
                    (TrackSendCategory::Send, self.index - hw_output_count)
                }
            }
        }
    }

    fn send_ref(&self) -> TrackSendRef {
        match self.direction {
            Send => TrackSendRef::Send(self.index),
            Receive => TrackSendRef::Receive(self.index),
        }
    }

    pub fn name(&self) -> ReaperString {
        if self.load_and_check_if_necessary_or_err().is_err() {
            return ReaperString::default();
        }
        const BUFFER_SIZE: u32 = 256;
        match self.direction {
            Send => unsafe {
                Reaper::get()
                    .medium_reaper()
                    .get_track_send_name(self.track().raw_unchecked(), self.index, BUFFER_SIZE)
                    .expect("send doesn't exist")
            },
            Receive => unsafe {
                Reaper::get()
                    .medium_reaper()
                    .get_track_receive_name(self.track().raw_unchecked(), self.index, BUFFER_SIZE)
                    .expect("receive doesn't exist")
            },
        }
    }

    pub fn pan(&self) -> ReaperResult<Pan> {
        self.load_and_check_if_necessary_or_err()?;
        Ok(Pan::from_reaper_value(self.vol_pan()?.pan))
    }

    pub fn set_pan(&self, pan: Pan, edit_mode: EditMode) -> ReaperResult<()> {
        self.load_and_check_if_necessary_or_err()?;
        unsafe {
            Reaper::get().medium_reaper().set_track_send_ui_pan(
                self.track().raw_unchecked(),
                self.send_ref(),
                pan.reaper_value(),
                edit_mode,
            )?;
        }
        Ok(())
    }

    pub fn is_muted(&self) -> ReaperResult<bool> {
        self.load_and_check_if_necessary_or_err()?;
        let res = match self.direction {
            Send => unsafe {
                Reaper::get()
                    .medium_reaper()
                    .get_track_send_ui_mute(self.track().raw_unchecked(), self.index())?
            },
            Receive => unsafe {
                Reaper::get()
                    .medium_reaper()
                    .get_track_receive_ui_mute(self.track().raw_unchecked(), self.index())?
            },
        };
        Ok(res)
    }

    pub fn mute(&self) -> ReaperResult<()> {
        self.load_and_check_if_necessary_or_err()?;
        self.set_muted(true)
    }

    pub fn unmute(&self) -> ReaperResult<()> {
        self.load_and_check_if_necessary_or_err()?;
        self.set_muted(false)
    }

    fn set_muted(&self, muted: bool) -> ReaperResult<()> {
        if self.is_muted()? != muted {
            unsafe {
                Reaper::get()
                    .medium_reaper
                    .toggle_track_send_ui_mute(self.track().raw_unchecked(), self.send_ref())?;
            }
        }
        Ok(())
    }

    pub fn is_mono(&self) -> bool {
        if self.load_and_check_if_necessary_or_err().is_err() {
            return false;
        }
        self.prop_is_enabled(TrackSendAttributeKey::Mono)
    }

    pub fn set_mono(&self, mono: bool) -> ReaperResult<()> {
        self.load_and_check_if_necessary_or_err()?;
        self.set_prop_enabled(TrackSendAttributeKey::Mono, mono)
    }

    pub fn phase_is_inverted(&self) -> bool {
        if self.load_and_check_if_necessary_or_err().is_err() {
            return false;
        }
        self.prop_is_enabled(TrackSendAttributeKey::Phase)
    }

    pub fn set_phase_inverted(&self, inverted: bool) -> ReaperResult<()> {
        self.load_and_check_if_necessary_or_err()?;
        self.set_prop_enabled(TrackSendAttributeKey::Phase, inverted)
    }

    pub fn set_raw_midi_flags(&self, flags: u32) -> ReaperResult<()> {
        self.load_and_check_if_necessary_or_err()?;
        self.set_prop_numeric_value(TrackSendAttributeKey::MidiFlags, flags as _)
    }

    pub fn set_raw_src_channel(&self, raw_src_channel: i32) -> ReaperResult<()> {
        self.load_and_check_if_necessary_or_err()?;
        self.set_prop_numeric_value(TrackSendAttributeKey::SrcChan, raw_src_channel as _)
    }

    pub fn set_raw_dst_channel(&self, raw_dst_channel: u32) -> ReaperResult<()> {
        self.load_and_check_if_necessary_or_err()?;
        self.set_prop_numeric_value(TrackSendAttributeKey::DstChan, raw_dst_channel as _)
    }

    pub fn set_automation_mode(&self, mode: AutomationMode) -> ReaperResult<()> {
        self.load_and_check_if_necessary_or_err()?;
        self.set_prop_numeric_value(TrackSendAttributeKey::AutoMode, mode.to_raw() as _)
    }

    pub fn automation_mode(&self) -> AutomationMode {
        if self.load_and_check_if_necessary_or_err().is_err() {
            return AutomationMode::TrimRead;
        }
        let raw_mode = self.prop_numeric_value(TrackSendAttributeKey::AutoMode) as i32;
        AutomationMode::from_raw(raw_mode)
    }

    fn set_prop_enabled(&self, key: TrackSendAttributeKey, enabled: bool) -> ReaperResult<()> {
        self.load_and_check_if_necessary_or_err()?;
        self.set_prop_numeric_value(key, if enabled { 1.0 } else { 0.0 })
    }

    fn prop_is_enabled(&self, key: TrackSendAttributeKey) -> bool {
        self.prop_numeric_value(key) > 0.0
    }

    fn set_prop_numeric_value(&self, key: TrackSendAttributeKey, value: f64) -> ReaperResult<()> {
        let (category, index) = self.category_with_index();
        unsafe {
            Reaper::get().medium_reaper().set_track_send_info_value(
                self.track().raw_unchecked(),
                category,
                index,
                key,
                value,
            )?;
        }
        Ok(())
    }

    fn prop_numeric_value(&self, key: TrackSendAttributeKey) -> f64 {
        let (category, index) = self.category_with_index();
        unsafe {
            Reaper::get().medium_reaper().get_track_send_info_value(
                self.track().raw_unchecked(),
                category,
                index,
                key,
            )
        }
    }

    pub fn delete(&self) -> ReaperResult<()> {
        if self.load_and_check_if_necessary_or_err().is_err() {
            return Ok(());
        }
        let (category, index) = self.category_with_index();
        unsafe {
            Reaper::get().medium_reaper().remove_track_send(
                self.track().raw_unchecked(),
                category,
                index,
            )?;
        }
        Ok(())
    }

    fn load_and_check_if_necessary_or_err(&self) -> ReaperResult<()> {
        self.track.load_and_check_if_necessary_or_err()?;
        if !self.index_is_in_range_internal() {
            return Err(ReaperError::new("track route index out of range"));
        }
        Ok(())
    }

    fn index_is_in_range_internal(&self) -> bool {
        let count = match self.direction {
            Receive => self.track.receive_count(),
            Send => self.track.send_count(),
        };
        self.index < count
    }
}

impl fmt::Display for TrackRoute {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.name().to_str())
    }
}

fn get_partner_track(track: &Track, direction: TrackSendDirection, index: u32) -> Option<Track> {
    let raw = get_partner_track_raw(track, direction, index)?;
    let track = Track::new(raw, Some(track.project().raw()));
    Some(track)
}

fn get_partner_track_raw(
    track: &Track,
    direction: TrackSendDirection,
    index: u32,
) -> Option<MediaTrack> {
    let res = match direction {
        Receive => unsafe {
            Reaper::get().medium_reaper().get_track_send_info_srctrack(
                track.raw_unchecked(),
                TrackSendDirection::Receive,
                index,
            )
        },
        Send => unsafe {
            Reaper::get().medium_reaper().get_track_send_info_desttrack(
                track.raw_unchecked(),
                TrackSendDirection::Send,
                index,
            )
        },
    };
    res.ok()
}

#[derive(Clone, Eq, PartialEq, Debug)]
pub enum TrackRoutePartner {
    Track(Track),
    HardwareOutput(u32),
}

#[derive(Copy, Clone, Eq, PartialEq, Debug)]
pub enum SendPartnerType {
    Track,
    HardwareOutput,
}

impl SendPartnerType {
    pub fn to_category(self) -> TrackSendCategory {
        use SendPartnerType::*;
        match self {
            Track => TrackSendCategory::Send,
            HardwareOutput => TrackSendCategory::HardwareOutput,
        }
    }
}
