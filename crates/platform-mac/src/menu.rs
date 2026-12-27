//! The menu bar as data lives in `exodus-shell`; this adds the AppKit selector of each action.

pub use exodus_shell::menu::*;

use crate::app::Action;

/// The selector a menu item of `action` sends to the key window's view (nul-terminated).
pub fn selector(action: Action) -> &'static str {
    match action {
        Action::Undo => "undo:\0",
        Action::Redo => "redo:\0",
        Action::Cut => "cut:\0",
        Action::Copy => "copy:\0",
        Action::Paste => "paste:\0",
        Action::SelectAll => "selectAll:\0",
        Action::ToggleInspector => "exodusToggleInspector:\0",
        Action::ExportGraph => "exodusExportGraph:\0",
        Action::CopyGraph => "exodusCopyGraph:\0",
        Action::FitPage => "exodusFitPage:\0",
        Action::ZoomIn => "exodusZoomIn:\0",
        Action::ZoomOut => "exodusZoomOut:\0",
        Action::CloseTab => "exodusCloseTab:\0",
        Action::Plot => "exodusPlot:\0",
        Action::Save => "exodusSave:\0",
        Action::SaveAs => "exodusSaveAs:\0",
        Action::AddText => "exodusAddText:\0",
        Action::DrawLine => "exodusDrawLine:\0",
        Action::DrawArrow => "exodusDrawArrow:\0",
        Action::DrawRectangle => "exodusDrawRectangle:\0",
        Action::DrawEllipse => "exodusDrawEllipse:\0",
        Action::LayerAndPage => "exodusLayerAndPage:\0",
        Action::Find => "exodusFind:\0",
        Action::ExportCsv => "exodusExportCsv:\0",
        Action::ExportTsv => "exodusExportTsv:\0",
        Action::CopyWithLabels => "exodusCopyWithLabels:\0",
        Action::SortAscending => "exodusSortAscending:\0",
        Action::SortDescending => "exodusSortDescending:\0",
        Action::FindInSheet => "exodusFindInSheet:\0",
        Action::GoToRow => "exodusGoToRow:\0",
        Action::Mask => "exodusMask:\0",
        Action::Unmask => "exodusUnmask:\0",
        Action::FillDown => "exodusFillDown:\0",
        Action::FillSeries => "exodusFillSeries:\0",
        Action::RemoveDuplicates => "exodusRemoveDuplicates:\0",
        Action::Transpose => "exodusTranspose:\0",
        Action::InsertSheet => "exodusInsertSheet:\0",
        Action::Describe => "exodusDescribe:\0",
        Action::Compare => "exodusCompare:\0",
        Action::Quality => "exodusQuality:\0",
        Action::Process => "exodusProcess:\0",
        Action::Peaks => "exodusPeaks:\0",
        Action::NewWorkbook => "exodusNewWorkbook:\0",
        Action::NewFolder => "exodusNewFolder:\0",
        Action::NewNote => "exodusNewNote:\0",
        Action::Rename => "exodusRename:\0",
        Action::Duplicate => "exodusDuplicate:\0",
        Action::DeleteItem => "exodusDeleteItem:\0",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_action_has_its_own_selector() {
        for a in Action::ALL {
            assert!(selector(a).ends_with(":\0"));
        }
        let mut sels: Vec<&str> = Action::ALL.iter().map(|&a| selector(a)).collect();
        sels.sort_unstable();
        sels.dedup();
        assert_eq!(sels.len(), Action::ALL.len());
    }
}
