//! The web view behind preview mode. It runs no scripts, and a clicked link
//! goes to the browser rather than replacing the preview.

use std::ffi::c_void;
use std::ptr::NonNull;

use objc2::rc::Retained;
use objc2::runtime::{AnyObject, ProtocolObject};
use objc2::{MainThreadMarker, MainThreadOnly, define_class, msg_send};
use objc2_app_kit::NSWorkspace;
use objc2_foundation::{NSNumber, NSObject, NSObjectProtocol, NSString, NSURL, ns_string};
use objc2_web_kit::{
    WKNavigationAction, WKNavigationActionPolicy, WKNavigationDelegate, WKNavigationType,
    WKWebView, WKWebViewConfiguration,
};

use crate::document::edit::link_url;

define_class!(
    // SAFETY: NSObject has no subclassing rules and there is no Drop impl.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    struct Links;

    // SAFETY: the protocol has no requirements.
    unsafe impl NSObjectProtocol for Links {}

    // SAFETY: the signature is the one the protocol declares.
    unsafe impl WKNavigationDelegate for Links {
        #[unsafe(method(webView:decidePolicyForNavigationAction:decisionHandler:))]
        fn decide(
            &self,
            _: &WKWebView,
            action: &WKNavigationAction,
            decide: &block2::DynBlock<dyn Fn(WKNavigationActionPolicy)>,
        ) {
            // SAFETY: plain getters on the action WebKit passed in.
            let (clicked, url) = unsafe {
                let url = action.request().URL();
                (
                    action.navigationType() == WKNavigationType::LinkActivated,
                    url.and_then(|u| u.absoluteString()).map(|s| s.to_string()),
                )
            };
            let url = url.unwrap_or_default();
            // Footnotes and other places within the page are followed.
            if !clicked || url.starts_with("about:blank#") {
                decide.call((WKNavigationActionPolicy::Allow,));
                return;
            }
            if let Some(url) = link_url(&url)
                && let Some(url) = NSURL::URLWithString(&NSString::from_str(&url))
            {
                NSWorkspace::sharedWorkspace().openURL(&url);
            }
            decide.call((WKNavigationActionPolicy::Cancel,));
        }
    }
);

pub struct WebPreview {
    web: Retained<WKWebView>,
    /// The web view holds its delegate weakly.
    _links: Retained<Links>,
}

impl WebPreview {
    /// Must be called on the main thread.
    pub fn new() -> Option<Self> {
        let mtm = MainThreadMarker::new()?;
        // SAFETY: plain construction and configuration on the main thread.
        unsafe {
            let configuration = WKWebViewConfiguration::new(mtm);
            configuration
                .defaultWebpagePreferences()
                .setAllowsContentJavaScript(false);
            let web = WKWebView::initWithFrame_configuration(
                WKWebView::alloc(mtm),
                Default::default(),
                &configuration,
            );
            // Or it flashes white before the page is drawn.
            let no = NSNumber::numberWithBool(false);
            let _: () = msg_send![&web, setValue: &*no, forKey: ns_string!("drawsBackground")];
            let links: Retained<Links> = msg_send![Links::alloc(mtm), init];
            web.setNavigationDelegate(Some(ProtocolObject::from_ref(&*links)));
            Some(Self { web, _links: links })
        }
    }

    pub fn show(&self, html: &str) {
        // SAFETY: a live web view on the main thread.
        unsafe {
            self.web
                .loadHTMLString_baseURL(&NSString::from_str(html), None);
        }
    }

    /// The `NSView`, for GPUI to place in the window.
    pub fn view(&self) -> NonNull<c_void> {
        NonNull::from(&*self.web as &AnyObject).cast()
    }
}
