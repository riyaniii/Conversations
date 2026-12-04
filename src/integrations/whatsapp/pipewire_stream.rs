use std::os::fd::{AsRawFd, OwnedFd};

use gstreamer as gst;
use gstreamer::prelude::*;
use gstreamer_app as gst_app;
use gstreamer_video as gst_video;
use gstreamer_video::prelude::*;
use zbus::blocking::Connection;

pub struct Frame<'a> {
    pub width: usize,
    pub height: usize,
    pub planes: [(&'a [u8], usize); 3],
}

pub struct PipeWireStream {
    pipeline: gst::Pipeline,
    sink: gst_app::AppSink,
    size: (usize, usize),
    _fd: OwnedFd,
    _portal: Connection,
}

impl PipeWireStream {
    pub fn open(
        portal: Connection,
        fd: OwnedFd,
        target: &str,
        size: (usize, usize),
        fps: u32,
    ) -> Result<Self, String> {
        gst::init().map_err(|error| format!("GStreamer is unavailable: {error}"))?;
        let (width, height) = size;
        let description = format!(
            "pipewiresrc fd={} {target} do-timestamp=true keepalive-time=1000 ! videorate ! videoconvert ! videoscale ! video/x-raw,format=I420,width={width},height={height},framerate={fps}/1,pixel-aspect-ratio=1/1 ! appsink name=sink max-buffers=2 drop=true sync=false",
            fd.as_raw_fd()
        );
        let pipeline = gst::parse::launch(&description)
            .map_err(|error| format!("could not build the video pipeline: {error}"))?
            .downcast::<gst::Pipeline>()
            .map_err(|_| "the video pipeline is not a pipeline".to_owned())?;
        let sink = pipeline
            .by_name("sink")
            .and_then(|sink| sink.downcast::<gst_app::AppSink>().ok())
            .ok_or("the video pipeline has no sink")?;
        pipeline
            .set_state(gst::State::Playing)
            .map_err(|error| format!("could not start the video stream: {error}"))?;
        Ok(Self {
            pipeline,
            sink,
            size: (width, height),
            _fd: fd,
            _portal: portal,
        })
    }

    pub fn size(&self) -> (usize, usize) {
        self.size
    }

    pub fn read<R>(&mut self, convert: impl FnOnce(Frame<'_>) -> R) -> Result<Option<R>, String> {
        if self.sink.is_eos() {
            return Err("the stream stopped".to_owned());
        }
        if let Some(message) = self.pipeline.bus().and_then(|bus| bus.pop_filtered(&[gst::MessageType::Error])) {
            if let gst::MessageView::Error(error) = message.view() {
                return Err(error.error().to_string());
            }
        }
        let Some(sample) = self.sink.try_pull_sample(gst::ClockTime::from_mseconds(100)) else {
            return Ok(None);
        };
        let (Some(buffer), Some(caps)) = (sample.buffer(), sample.caps()) else {
            return Ok(None);
        };
        let info = gst_video::VideoInfo::from_caps(caps).map_err(|error| error.to_string())?;
        let frame = gst_video::VideoFrameRef::from_buffer_ref_readable(buffer, &info).map_err(|error| error.to_string())?;
        let plane = |index: u32| -> Result<(&[u8], usize), String> {
            let data = frame.plane_data(index).map_err(|error| error.to_string())?;
            let stride = usize::try_from(frame.plane_stride()[index as usize]).unwrap_or_default();
            Ok((data, stride))
        };
        let planes = [plane(0)?, plane(1)?, plane(2)?];
        Ok(Some(convert(Frame {
            width: frame.width() as usize,
            height: frame.height() as usize,
            planes,
        })))
    }

    pub fn stop(&mut self) {
        let _ = self.pipeline.set_state(gst::State::Null);
    }
}

impl Drop for PipeWireStream {
    fn drop(&mut self) {
        self.stop();
    }
}
