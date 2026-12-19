//! Hands each frame to the fixture recorder as the server sent it (spec
//! M3-01): the typed [`crate::Envelope`] drops the fields this build doesn't
//! know, and those are what a fixture is for. Without the `recorder` feature,
//! so in the app, a tap is empty and does nothing.

#[cfg(feature = "recorder")]
use tokio::sync::mpsc;

/// Where frames go besides the output channel. The default goes nowhere.
#[derive(Debug, Default)]
pub(crate) struct FrameTap {
    #[cfg(feature = "recorder")]
    frames: Option<mpsc::UnboundedSender<String>>,
}

impl FrameTap {
    /// A tap and the end the frames come out of. One frame is sent before
    /// each [`crate::WsOutput::Event`] and waits there for it, so the output
    /// channel's capacity bounds this one too.
    #[cfg(feature = "recorder")]
    pub(crate) fn new() -> (Self, mpsc::UnboundedReceiver<String>) {
        let (sender, frames) = mpsc::unbounded_channel();
        let tap = Self {
            frames: Some(sender),
        };
        (tap, frames)
    }

    /// Sends a copy of `frame`, if anyone listens.
    #[cfg(feature = "recorder")]
    pub(crate) fn send(&self, frame: &str) {
        if let Some(frames) = &self.frames {
            let _ = frames.send(frame.to_owned());
        }
    }

    /// Nobody listens.
    #[cfg(not(feature = "recorder"))]
    pub(crate) fn send(&self, _frame: &str) {}
}
