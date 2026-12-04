//! The document session an editor works on: the document plus its file
//! records (`docs/design/document.md#core-records`).

use sumi_document::Document;
use sumi_editor::DocumentHost;
use sumi_persist::Session;

/// A persist session handed to the editor as its document host.
#[derive(Debug)]
pub struct DocSession(pub Session);

impl DocumentHost for DocSession {
    fn document(&self) -> &Document {
        self.0.document()
    }

    fn document_mut(&mut self) -> &mut Document {
        self.0.document_mut()
    }

    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
    }
}
