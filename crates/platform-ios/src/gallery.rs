//! Adds photos to the app Photos. It may only add, not look at the others.

use std::path::Path;
use std::sync::mpsc;
use std::time::Duration;

use block2::RcBlock;
use flashback_ports::sharing::{PhotoGallery, ShareError};
use objc2::runtime::Bool;
use objc2_foundation::{NSError, NSString, NSURL};
use objc2_photos::{
    PHAccessLevel, PHAssetCreationRequest, PHAssetResourceCreationOptions, PHAssetResourceType,
    PHAuthorizationStatus, PHPhotoLibrary,
};

use crate::main_thread::reason;

/// The user may take a while to answer the question for the permission.
const TIMEOUT: Duration = Duration::from_secs(120);

pub struct IosGallery;

fn failed(reason: &str) -> ShareError {
    ShareError::Failed(reason.to_owned())
}

/// Asks the user only the first time.
fn allowed() -> Result<bool, ShareError> {
    let (sender, status) = mpsc::channel();
    let answer = RcBlock::new(move |status: PHAuthorizationStatus| {
        let _ = sender.send(status);
    });
    // SAFETY: `Info.plist` has the reason that iOS shows, without which this
    // call would end the app.
    unsafe {
        PHPhotoLibrary::requestAuthorizationForAccessLevel_handler(PHAccessLevel::AddOnly, &answer);
    }
    let status = status.recv_timeout(TIMEOUT);
    let status = status.map_err(|_| failed("iOS does not answer"))?;
    Ok(matches!(
        status,
        PHAuthorizationStatus::Authorized | PHAuthorizationStatus::Limited
    ))
}

impl PhotoGallery for IosGallery {
    /// Without the permission to look at all photos, an earlier copy cannot be
    /// found and stays.
    fn add(&self, photo: &Path, name: &str) -> Result<(), ShareError> {
        if !allowed()? {
            return Err(failed(
                "the app may not add photos. Allow it in the settings of the iPhone, under Photos",
            ));
        }
        let path = photo.to_str();
        let path = path.ok_or_else(|| failed("the name of the file cannot be used"))?;
        let (path, name) = (path.to_owned(), name.to_owned());
        let change = RcBlock::new(move || {
            let file = NSURL::fileURLWithPath(&NSString::from_str(&path));
            // SAFETY: inside a block of changes, as iOS demands.
            unsafe {
                let options = PHAssetResourceCreationOptions::new();
                options.setOriginalFilename(Some(&NSString::from_str(&name)));
                PHAssetCreationRequest::creationRequestForAsset()
                    .addResourceWithType_fileURL_options(
                        PHAssetResourceType::Photo,
                        &file,
                        Some(&options),
                    );
            }
        });
        let (sender, done) = mpsc::channel();
        let answer = RcBlock::new(move |done: Bool, error: *mut NSError| {
            let problem = reason(error).unwrap_or_else(|| "iOS gives no reason".to_owned());
            let _ = sender.send(if done.as_bool() { Ok(()) } else { Err(problem) });
        });
        // SAFETY: both blocks own what they use, and iOS copies them.
        unsafe {
            PHPhotoLibrary::sharedPhotoLibrary()
                .performChanges_completionHandler(RcBlock::as_ptr(&change), Some(&answer));
        }
        let done = done.recv_timeout(TIMEOUT);
        done.map_err(|_| failed("iOS does not answer"))?
            .map_err(ShareError::Failed)
    }
}
