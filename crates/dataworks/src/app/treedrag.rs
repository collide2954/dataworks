// SPDX-License-Identifier: Apache-2.0
//! Dragging in the Project tree, as in JetBrains IDEs: drag a file or
//! folder onto a folder and the folder under the pointer lights up; let go
//! and DataWorks asks before moving it there.

use std::path::{Path, PathBuf};

use iced::{Point, Task};

use super::menu::Prompt;
use super::{App, MenuEvent, Message};

/// How far the pointer travels before a press on a row becomes a drag.
const SLOP: f32 = 4.0;

/// A press on a tree row, becoming a drag once the pointer moves.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct TreeDrag {
    /// What is dragged.
    pub from: PathBuf,
    /// Where the pointer was first seen after the press.
    start: Option<Point>,
    /// Whether the pointer has moved far enough to drag.
    pub moving: bool,
}

/// The pointer in the Project tree.
#[derive(Debug, Clone)]
pub(crate) enum TreeDragEvent {
    /// Over a row.
    Enter(PathBuf),
    /// Off a row.
    Leave(PathBuf),
    /// The left button went down, anywhere.
    Press,
    /// The pointer moved, during a press.
    Moved(Point),
    /// The left button went up, anywhere.
    Release,
}

impl App {
    pub(super) fn tree_drag(&mut self, event: TreeDragEvent) -> Task<Message> {
        let tree = &mut self.keys.tree;
        match event {
            TreeDragEvent::Enter(path) => tree.hover = Some(path),
            TreeDragEvent::Leave(path) => {
                if tree.hover.as_ref() == Some(&path) {
                    tree.hover = None;
                }
            }
            TreeDragEvent::Press => {
                tree.drag = tree.hover.clone().map(|from| TreeDrag {
                    from,
                    start: None,
                    moving: false,
                });
            }
            TreeDragEvent::Moved(at) => {
                if let Some(drag) = &mut tree.drag {
                    match drag.start {
                        None => drag.start = Some(at),
                        Some(start) if start.distance(at) > SLOP => drag.moving = true,
                        Some(_) => {}
                    }
                }
            }
            TreeDragEvent::Release => {
                let to = self.drop_folder();
                if let (Some(drag), Some(to)) = (self.keys.tree.drag.take(), to) {
                    return self.update(Message::Menu(MenuEvent::Ask(Prompt::Move(drag.from, to))));
                }
                self.keys.tree.drag = None;
            }
        }
        Task::none()
    }

    /// Whether a press in the tree may turn into a drag: the pointer then
    /// needs following.
    pub(crate) fn tree_pressed(&self) -> bool {
        self.keys.tree.drag.is_some()
    }

    /// Whether something is being dragged in the tree.
    pub(crate) fn tree_dragging(&self) -> bool {
        self.keys.tree.drag.as_ref().is_some_and(|d| d.moving)
    }

    /// The folder a drag would drop into: the one under the pointer, or the
    /// folder of the file under it. None while nothing is dragged, and
    /// where the dragged item already is or would go inside itself.
    pub(crate) fn drop_folder(&self) -> Option<PathBuf> {
        let drag = self.keys.tree.drag.as_ref().filter(|d| d.moving)?;
        let over = self.keys.tree.hover.as_ref()?;
        let folder = if self.is_tree_folder(over) {
            over.clone()
        } else {
            over.parent()?.to_path_buf()
        };
        let stays = drag.from.parent() == Some(folder.as_path());
        (!stays && !folder.starts_with(&drag.from)).then_some(folder)
    }

    /// Whether `path` is a folder row of the tree.
    fn is_tree_folder(&self, path: &Path) -> bool {
        self.explorer.root.as_deref() == Some(path)
            || self.explorer.is_expanded(path)
            || path.is_dir()
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;
    use crate::app::PromptEvent;
    use crate::app::tests::app;
    use crate::args::Args;

    fn drag(a: &mut App, from: &Path, over: &Path) {
        let _task = a.update(Message::TreeDrag(TreeDragEvent::Enter(from.into())));
        let _task = a.update(Message::TreeDrag(TreeDragEvent::Press));
        let _task = a.update(Message::TreeDrag(TreeDragEvent::Moved(Point::new(
            10.0, 10.0,
        ))));
        let _task = a.update(Message::TreeDrag(TreeDragEvent::Leave(from.into())));
        let _task = a.update(Message::TreeDrag(TreeDragEvent::Enter(over.into())));
        let _task = a.update(Message::TreeDrag(TreeDragEvent::Moved(Point::new(
            10.0, 60.0,
        ))));
    }

    #[test]
    fn dropping_on_a_folder_asks_to_move_there() {
        let d = tempfile::tempdir().unwrap();
        fs::create_dir(d.path().join("data")).unwrap();
        fs::write(d.path().join("a.py"), "").unwrap();
        fs::write(d.path().join("data/b.csv"), "x\n1\n").unwrap();
        let mut a = app(Args {
            workspace: Some(d.path().into()),
            ..Args::default()
        });
        let file = d.path().join("a.py");
        // Over a file in the folder: the folder is where it goes.
        drag(&mut a, &file, &d.path().join("data/b.csv"));
        assert_eq!(a.drop_folder(), Some(d.path().join("data")));
        let _task = a.update(Message::TreeDrag(TreeDragEvent::Release));
        assert!(!a.tree_pressed(), "the drag ends");
        let asked = a.menus.prompt.as_ref().map(|p| p.prompt.clone());
        assert_eq!(
            asked,
            Some(Prompt::Move(file.clone(), d.path().join("data")))
        );
        // Yes: it moves, and the tab open on it follows.
        let _task = a.update(Message::Open(file.clone()));
        let _task = a.update(Message::Prompt(PromptEvent::Submit));
        let moved = d.path().join("data/a.py");
        assert!(moved.is_file() && !file.exists(), "moved");
        assert!(a.tabs.iter().any(|t| t.path == moved && t.title == "a.py"));
        assert!(a.menus.prompt.is_none(), "the prompt closes");
    }

    #[test]
    fn a_click_or_a_drop_where_it_is_moves_nothing() {
        let d = tempfile::tempdir().unwrap();
        fs::create_dir(d.path().join("data")).unwrap();
        fs::write(d.path().join("a.py"), "").unwrap();
        fs::write(d.path().join("b.py"), "").unwrap();
        let mut a = app(Args {
            workspace: Some(d.path().into()),
            ..Args::default()
        });
        let file = d.path().join("a.py");
        // A press without moving is a click.
        let _task = a.update(Message::TreeDrag(TreeDragEvent::Enter(file.clone())));
        let _task = a.update(Message::TreeDrag(TreeDragEvent::Press));
        let _task = a.update(Message::TreeDrag(TreeDragEvent::Moved(Point::new(
            1.0, 1.0,
        ))));
        let _task = a.update(Message::TreeDrag(TreeDragEvent::Moved(Point::new(
            2.0, 2.0,
        ))));
        assert_eq!(a.drop_folder(), None, "not dragging yet");
        let _task = a.update(Message::TreeDrag(TreeDragEvent::Release));
        // Onto a file beside it: it is there already.
        drag(&mut a, &file, &d.path().join("b.py"));
        assert_eq!(a.drop_folder(), None);
        // A folder into itself.
        let data = d.path().join("data");
        drag(&mut a, &data, &data);
        assert_eq!(a.drop_folder(), None);
        let _task = a.update(Message::TreeDrag(TreeDragEvent::Release));
        assert!(a.menus.prompt.is_none(), "nothing asked");
    }
}
