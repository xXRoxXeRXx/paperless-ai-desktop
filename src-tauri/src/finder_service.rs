//! The entry in the Finder (#68): a macOS Service, declared as `NSServices` in `Info.plist`.
//!
//! macOS starts the app if it is not running and then calls [`ServicesProvider`] with the selected
//! files on a pasteboard. They do not come as arguments, and no second copy starts.

use objc2::rc::Retained;
use objc2::runtime::{AnyClass, AnyObject, NSObject};
use objc2::{define_class, msg_send, AnyThread, ClassType, DefinedClass, MainThreadMarker};
use objc2_app_kit::{NSApplication, NSPasteboard, NSPasteboardURLReadingFileURLsOnlyKey};
use objc2_foundation::{NSArray, NSDictionary, NSNumber, NSString, NSURL};
use std::path::{Path, PathBuf};

type OnFiles = Box<dyn Fn(Vec<String>)>;

define_class!(
    // SAFETY: NSObject has no requirements for subclasses, and the class does not implement Drop.
    #[unsafe(super(NSObject))]
    #[name = "PaperlessAiDesktopServicesProvider"]
    #[ivars = OnFiles]
    struct ServicesProvider;

    impl ServicesProvider {
        // The selector is made of `NSMessage` in Info.plist and the fixed rest.
        #[unsafe(method(sendFiles:userData:error:))]
        fn send_files(
            &self,
            pasteboard: &NSPasteboard,
            _user_data: Option<&NSString>,
            _error: *mut *mut NSString,
        ) {
            (self.ivars())(paths_on(pasteboard));
        }
    }
);

impl ServicesProvider {
    fn new(on_files: OnFiles) -> Retained<Self> {
        let this = Self::alloc().set_ivars(on_files);
        // SAFETY: `init` of NSObject takes no arguments and returns the object.
        unsafe { msg_send![super(this), init] }
    }
}

/// Calls `on_files` on the main thread with the paths of the files the user sends from the Finder.
/// macOS delivers the files the app was started for once its launch has finished, so this belongs
/// into the setup.
pub fn register(on_files: impl Fn(Vec<String>) + 'static) {
    let Some(main_thread) = MainThreadMarker::new() else {
        log::error!("Finder service: not registered outside the main thread");
        return;
    };
    let provider = ServicesProvider::new(Box::new(on_files));
    // SAFETY: the provider answers the message named in Info.plist. The application retains it.
    unsafe { NSApplication::sharedApplication(main_thread).setServicesProvider(Some(&provider)) };
}

/// The paths of the files on the pasteboard, spelled as on disk.
fn paths_on(pasteboard: &NSPasteboard) -> Vec<String> {
    let classes = NSArray::<AnyClass>::from_slice(&[NSURL::class()]);
    let files_only = NSNumber::new_bool(true);
    let files_only: &AnyObject = &files_only;
    // SAFETY: NSURL can be read from a pasteboard, and the option takes a boolean number.
    let urls = unsafe {
        let options =
            NSDictionary::from_slices(&[NSPasteboardURLReadingFileURLsOnlyKey], &[files_only]);
        pasteboard.readObjectsForClasses_options(&classes, Some(&options))
    };
    urls.iter()
        .flat_map(|urls| urls.iter())
        .filter_map(|url| url.downcast::<NSURL>().ok()?.path())
        .map(|path| as_on_disk(&path.to_string()))
        .collect()
}

/// The path with every name spelled as on disk. A file URL splits an umlaut into two code points
/// ("ü" becomes "u" and a diaeresis). macOS opens the file under either spelling, but the Document
/// and the comparison with a Watched Folder need the real one.
fn as_on_disk(path: &str) -> String {
    if path.is_ascii() {
        return path.to_owned();
    }
    let mut spelled = PathBuf::new();
    for name in Path::new(path) {
        let name = name.to_string_lossy();
        let on_disk = if name.is_ascii() {
            None
        } else {
            name_in(&spelled, &name)
        };
        spelled.push(on_disk.as_deref().unwrap_or(&name));
    }
    spelled.to_string_lossy().into_owned()
}

/// How `directory` spells `name`; `None` when it cannot be listed or has no such entry.
fn name_in(directory: &Path, name: &str) -> Option<String> {
    let composed = |name: &str| {
        NSString::from_str(name)
            .precomposedStringWithCanonicalMapping()
            .to_string()
    };
    let wanted = composed(name);
    let mut found = None;
    for entry in std::fs::read_dir(directory).ok()?.flatten() {
        let Ok(entry) = entry.file_name().into_string() else {
            continue;
        };
        // Some file systems hold both spellings: then the one asked for is meant.
        if entry == name {
            return Some(entry);
        }
        if !entry.is_ascii() && composed(&entry) == wanted {
            found = Some(entry);
        }
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;
    use objc2::runtime::ProtocolObject;
    use std::cell::RefCell;
    use std::rc::Rc;

    #[test]
    fn hands_over_every_path_unchanged() {
        let root = tempfile::tempdir().unwrap();
        let directory = root.path().join("Büro");
        std::fs::create_dir(&directory).unwrap();
        let names = [
            "with space.pdf",
            "Ünïcode-ß.pdf",
            // The same umlaut in two code points, as some programs write it.
            "U\u{308}ber.pdf",
            "100% #1 ?&+;'\".pdf",
            "請求書.pdf",
        ];
        let paths: Vec<String> = names
            .iter()
            .map(|name| directory.join(name).to_str().unwrap().to_owned())
            .collect();
        let urls: Vec<_> = paths
            .iter()
            .map(|path| {
                std::fs::write(path, "content").unwrap();
                ProtocolObject::from_retained(NSURL::fileURLWithPath(&NSString::from_str(path)))
            })
            .collect();
        let pasteboard = NSPasteboard::pasteboardWithUniqueName();
        pasteboard.clearContents();
        assert!(pasteboard.writeObjects(&NSArray::from_retained_slice(&urls)));

        let received = Rc::new(RefCell::new(Vec::new()));
        let sink = received.clone();
        let provider =
            ServicesProvider::new(Box::new(move |paths| sink.borrow_mut().extend(paths)));
        // As macOS calls it.
        let _: () = unsafe {
            msg_send![
                &*provider,
                sendFiles: &*pasteboard,
                userData: None::<&NSString>,
                error: std::ptr::null_mut::<*mut NSString>(),
            ]
        };

        assert_eq!(*received.borrow(), paths);
    }
}
