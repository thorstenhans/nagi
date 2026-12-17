//! HTML to a paginated PDF: WebKit lays the page out off screen and macOS
//! prints it to a file.

use std::cell::{Cell, RefCell};
use std::ffi::c_void;
use std::path::{Path, PathBuf};

use objc2::rc::Retained;
use objc2::runtime::{AnyObject, ProtocolObject};
use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send, sel};
use objc2_app_kit::{
    NSBackingStoreType, NSPrintInfo, NSPrintJobSavingURL, NSPrintOperation, NSPrintSaveJob,
    NSPrintingPaginationMode, NSWindow, NSWindowStyleMask,
};
use objc2_foundation::{
    NSCopying, NSError, NSObject, NSObjectProtocol, NSPoint, NSRect, NSSize, NSString, NSURL,
};
use objc2_web_kit::{WKNavigation, WKNavigationDelegate, WKWebView, WKWebViewConfiguration};

/// Page margin in points, about 2 cm.
const MARGIN: f64 = 56.;

type Done = Box<dyn FnOnce(Result<(), String>)>;

struct State {
    target: PathBuf,
    /// Written first, so that a failure leaves the target alone.
    temporary: PathBuf,
    done: Cell<Option<Done>>,
    web: RefCell<Option<Retained<WKWebView>>>,
    window: RefCell<Option<Retained<NSWindow>>>,
}

thread_local! {
    /// Exports under way. WebKit and AppKit hold their delegates weakly.
    static ACTIVE: RefCell<Vec<Retained<Exporter>>> = const { RefCell::new(Vec::new()) };
}

define_class!(
    // SAFETY: NSObject has no subclassing rules and there is no Drop impl.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[ivars = State]
    struct Exporter;

    // SAFETY: the protocol has no requirements.
    unsafe impl NSObjectProtocol for Exporter {}

    // SAFETY: the signatures are those the protocol declares.
    unsafe impl WKNavigationDelegate for Exporter {
        #[unsafe(method(webView:didFinishNavigation:))]
        fn loaded(&self, _: &WKWebView, _: Option<&WKNavigation>) {
            self.print();
        }

        #[unsafe(method(webView:didFailNavigation:withError:))]
        fn failed(&self, _: &WKWebView, _: Option<&WKNavigation>, error: &NSError) {
            self.finish(Err(error.localizedDescription().to_string()));
        }

        #[unsafe(method(webViewWebContentProcessDidTerminate:))]
        fn crashed(&self, _: &WKWebView) {
            self.finish(Err("the page renderer stopped".into()));
        }
    }

    impl Exporter {
        #[unsafe(method(printOperationDidRun:success:contextInfo:))]
        fn printed(&self, _: &NSPrintOperation, success: bool, _: *mut c_void) {
            let state = self.ivars();
            let result = if success {
                std::fs::rename(&state.temporary, &state.target).map_err(|e| e.to_string())
            } else {
                Err("macOS could not print the page".into())
            };
            self.finish(result);
        }
    }
);

fn print_info() -> Retained<NSPrintInfo> {
    // A copy, so the shared settings stay as they are. Its paper size follows
    // the Mac's region.
    NSPrintInfo::sharedPrintInfo().copy()
}

impl Exporter {
    fn print(&self) {
        let state = self.ivars();
        let (Some(web), Some(window)) = (state.web.borrow().clone(), state.window.borrow().clone())
        else {
            return;
        };
        let info = print_info();
        info.setTopMargin(MARGIN);
        info.setBottomMargin(MARGIN);
        info.setLeftMargin(MARGIN);
        info.setRightMargin(MARGIN);
        info.setHorizontallyCentered(false);
        info.setVerticallyCentered(false);
        info.setHorizontalPagination(NSPrintingPaginationMode::Fit);
        info.setVerticalPagination(NSPrintingPaginationMode::Automatic);
        // SAFETY: the value and key are those AppKit documents for saving to
        // a file.
        unsafe {
            info.setJobDisposition(NSPrintSaveJob);
            let path = NSString::from_str(&state.temporary.to_string_lossy());
            let url = NSURL::fileURLWithPath(&path);
            info.dictionary()
                .setObject_forKey(&url, ProtocolObject::from_ref(NSPrintJobSavingURL));
        }
        // SAFETY: `info` is a valid print info.
        let operation = unsafe { web.printOperationWithPrintInfo(&info) };
        operation.setShowsPrintPanel(false);
        operation.setShowsProgressPanel(false);
        if let Some(view) = operation.view() {
            // WebKit prints nothing into a view without a size.
            view.setFrame(web.bounds());
        }
        // WebKit only prints through the run loop; `runOperation` hangs.
        // SAFETY: the selector matches `printed` above.
        unsafe {
            operation.runOperationModalForWindow_delegate_didRunSelector_contextInfo(
                &window,
                Some(self as &AnyObject),
                Some(sel!(printOperationDidRun:success:contextInfo:)),
                std::ptr::null_mut(),
            );
        }
    }

    fn finish(&self, result: Result<(), String>) {
        let state = self.ivars();
        let Some(done) = state.done.take() else {
            return;
        };
        if result.is_err() {
            let _ = std::fs::remove_file(&state.temporary);
        }
        state.web.borrow_mut().take();
        state.window.borrow_mut().take();
        ACTIVE.with_borrow_mut(|active| active.retain(|e| !std::ptr::eq(&**e, self)));
        done(result);
    }
}

/// Writes `html` to `target` as a PDF and calls `done` when it is written.
/// Must be called on the main thread, which has to keep running its loop.
pub fn export(html: &str, target: &Path, done: impl FnOnce(Result<(), String>) + 'static) {
    let Some(mtm) = MainThreadMarker::new() else {
        done(Err("not on the main thread".into()));
        return;
    };
    let name = target.file_name().unwrap_or_default().to_string_lossy();
    let temporary = target.with_file_name(format!(".{name}.nagi-{}.pdf", std::process::id()));

    // Lay the page out at the width it is printed at.
    let paper = print_info().paperSize();
    let frame = NSRect::new(
        NSPoint::new(0., 0.),
        NSSize::new(paper.width - 2. * MARGIN, paper.height - 2. * MARGIN),
    );

    let exporter = Exporter::alloc(mtm).set_ivars(State {
        target: target.to_owned(),
        temporary,
        done: Cell::new(Some(Box::new(done))),
        web: RefCell::new(None),
        window: RefCell::new(None),
    });
    // SAFETY: NSObject's initialiser.
    let exporter: Retained<Exporter> = unsafe { msg_send![super(exporter), init] };

    // SAFETY: plain construction and configuration on the main thread.
    unsafe {
        let configuration = WKWebViewConfiguration::new(mtm);
        configuration
            .defaultWebpagePreferences()
            .setAllowsContentJavaScript(false);
        let web =
            WKWebView::initWithFrame_configuration(WKWebView::alloc(mtm), frame, &configuration);
        // Never shown; printing needs a window to belong to.
        let window = NSWindow::initWithContentRect_styleMask_backing_defer(
            NSWindow::alloc(mtm),
            frame,
            NSWindowStyleMask::Borderless,
            NSBackingStoreType::Buffered,
            false,
        );
        window.setReleasedWhenClosed(false);
        if let Some(content) = window.contentView() {
            content.addSubview(&web);
        }
        web.setNavigationDelegate(Some(ProtocolObject::from_ref(&*exporter)));
        *exporter.ivars().web.borrow_mut() = Some(web.clone());
        *exporter.ivars().window.borrow_mut() = Some(window);
        ACTIVE.with_borrow_mut(|active| active.push(exporter.clone()));
        web.loadHTMLString_baseURL(&NSString::from_str(html), None);
    }
}
