//! The webcam's picture (GStreamer over PipeWire). Access goes through the desktop's camera
//! portal, which asks the user; the camera runs only while a `Camera` exists.

use std::os::fd::{AsRawFd, OwnedFd};

use gettextrs::gettext;
use gstreamer as gst;
use gstreamer::prelude::*;
use relm4::gtk::gio::prelude::{DBusProxyExt, UnixFDListExtManual};
use relm4::gtk::glib::variant::{Handle, ToVariant};
use relm4::gtk::{gdk, gio, glib};

const PORTAL: &str = "org.freedesktop.portal.Desktop";
const PORTAL_PATH: &str = "/org/freedesktop/portal/desktop";
const CAMERA_INTERFACE: &str = "org.freedesktop.portal.Camera";
const REQUEST_INTERFACE: &str = "org.freedesktop.portal.Request";

/// Rows of packed RGB, each padded to four bytes.
pub struct Frame {
    pub width: i32,
    pub height: i32,
    pub stride: usize,
    pub bytes: glib::Bytes,
}

impl Frame {
    pub fn texture(&self) -> gdk::Texture {
        gdk::MemoryTexture::new(
            self.width,
            self.height,
            gdk::MemoryFormat::R8g8b8,
            &self.bytes,
            self.stride,
        )
        .upcast()
    }
}

pub struct Camera {
    pipeline: gst::Pipeline,
    _watch: gst::bus::BusWatchGuard,
    /// PipeWire's connection from the portal, open while the pipeline uses it.
    remote: Option<OwnedFd>,
}

impl Camera {
    /// `on_frame` runs on a streaming thread, `on_error` on the main loop.
    pub fn start(
        remote: Option<OwnedFd>,
        on_frame: impl Fn(Frame) + Send + Sync + 'static,
        on_error: impl Fn(String) + 'static,
    ) -> Result<Self, String> {
        gst::init().map_err(|error| error.to_string())?;
        let source = match &remote {
            Some(fd) => format!("pipewiresrc fd={}", fd.as_raw_fd()),
            None => "pipewiresrc".to_owned(),
        };
        // Without the caps PipeWire can't tell that a camera is wanted: "target not found".
        let pipeline = gst::parse::launch(&format!(
            "{source} ! video/x-raw;image/jpeg ! decodebin ! videoconvert ! video/x-raw,format=RGB \
             ! appsink name=sink emit-signals=true max-buffers=1 drop=true"
        ))
        .map_err(|error| error.to_string())?
        .downcast::<gst::Pipeline>()
        .map_err(|_| gettext("The camera could not start"))?;

        let sink = pipeline
            .by_name("sink")
            .ok_or_else(|| gettext("The camera could not start"))?;
        sink.connect("new-sample", false, move |values| {
            let frame = values[0]
                .get::<gst::Element>()
                .ok()
                .and_then(|sink| sink.emit_by_name::<Option<gst::Sample>>("pull-sample", &[]))
                .and_then(|sample| read_frame(&sample));
            if let Some(frame) = frame {
                on_frame(frame);
            }
            Some(gst::FlowReturn::Ok.to_value())
        });

        let watch = pipeline
            .bus()
            .ok_or_else(|| gettext("The camera could not start"))?
            .add_watch_local(move |_, message| {
                if let gst::MessageView::Error(error) = message.view() {
                    on_error(error.error().to_string());
                }
                glib::ControlFlow::Continue
            })
            .map_err(|error| error.to_string())?;

        // A failure reaches `on_error` through the bus.
        pipeline.call_async(|pipeline| {
            let _ = pipeline.set_state(gst::State::Playing);
        });
        Ok(Self {
            pipeline,
            _watch: watch,
            remote,
        })
    }
}

impl Drop for Camera {
    fn drop(&mut self) {
        // Off the main thread: `pipewiresrc` can block here after a failed start.
        let remote = self.remote.take();
        self.pipeline.call_async(move |pipeline| {
            let _ = pipeline.set_state(gst::State::Null);
            drop(remote);
        });
    }
}

pub(super) fn read_frame(sample: &gst::Sample) -> Option<Frame> {
    let format = sample.caps()?.structure(0)?;
    let width = format.get::<i32>("width").ok()?;
    let height = format.get::<i32>("height").ok()?;
    let data = sample.buffer()?.map_readable().ok()?;
    let rows = usize::try_from(height).ok().filter(|rows| *rows > 0)?;
    Some(Frame {
        width,
        height,
        stride: data.len() / rows,
        bytes: glib::Bytes::from(data.as_slice()),
    })
}

/// Asks for the camera. `Ok(None)` when the desktop has no camera portal: PipeWire then
/// decides by itself.
pub async fn request_access() -> Result<Option<OwnedFd>, String> {
    let Ok(portal) = gio::DBusProxy::for_bus_future(
        gio::BusType::Session,
        gio::DBusProxyFlags::NONE,
        None,
        PORTAL,
        PORTAL_PATH,
        CAMERA_INTERFACE,
    )
    .await
    else {
        return Ok(None);
    };
    match portal
        .cached_property("IsCameraPresent")
        .and_then(|value| value.get::<bool>())
    {
        None => return Ok(None),
        Some(false) => return Err(gettext("No camera found")),
        Some(true) => {}
    }

    if !ask(&portal).await? {
        return Err(gettext(
            "Camera access is turned off. You can allow it in your system settings.",
        ));
    }
    let options = glib::VariantDict::new(None).end();
    let (reply, fds) = portal
        .call_with_unix_fd_list_future(
            "OpenPipeWireRemote",
            Some(&glib::Variant::tuple_from_iter([options])),
            gio::DBusCallFlags::NONE,
            -1,
            gio::UnixFDList::NONE,
        )
        .await
        .map_err(|error| error.message().to_owned())?;
    let index = reply
        .try_child_value(0)
        .and_then(|value| value.get::<Handle>())
        .map_or(0, |handle| handle.0);
    fds.ok_or_else(|| gettext("The camera could not start"))?
        .get(index)
        .map(Some)
        .map_err(|error| error.message().to_owned())
}

/// The portal answers with a signal on a request object whose path the caller can predict,
/// so the subscription is in place before the call.
async fn ask(portal: &gio::DBusProxy) -> Result<bool, String> {
    let connection = portal.connection();
    let token = format!("ggram{}", glib::random_int());
    let caller = connection
        .unique_name()
        .map(|name| name.trim_start_matches(':').replace('.', "_"))
        .unwrap_or_default();
    let path = format!("{PORTAL_PATH}/request/{caller}/{token}");

    let (sender, receiver) = relm4::channel::<u32>();
    let _subscription = connection.subscribe_to_signal(
        Some(PORTAL),
        Some(REQUEST_INTERFACE),
        Some("Response"),
        Some(&path),
        None,
        gio::DBusSignalFlags::NONE,
        move |signal| {
            let code = signal
                .parameters
                .try_child_value(0)
                .and_then(|value| value.get::<u32>());
            sender.emit(code.unwrap_or(2));
        },
    );

    let options = glib::VariantDict::new(None);
    options.insert_value("handle_token", &token.to_variant());
    portal
        .call_future(
            "AccessCamera",
            Some(&glib::Variant::tuple_from_iter([options.end()])),
            gio::DBusCallFlags::NONE,
            -1,
        )
        .await
        .map_err(|error| error.message().to_owned())?;
    Ok(receiver.recv().await == Some(0))
}
