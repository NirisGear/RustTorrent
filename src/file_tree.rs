use eframe::egui;
use librqbit::{ByteBufOwned, ValidatedTorrentMetaV1Info};

use crate::utils::human_bytes;

pub(crate) struct TreeNode {
    name: String,
    is_dir: bool,
    size: u64,
    file_index: Option<usize>,
    children: Vec<TreeNode>,
    checked: bool,
}

impl TreeNode {
    fn new(name: String, is_dir: bool, size: u64, file_index: Option<usize>) -> Self {
        Self {
            name,
            is_dir,
            size,
            file_index,
            children: Vec::new(),
            checked: true,
        }
    }

    fn set_checked(&mut self, value: bool) {
        self.checked = value;
        for child in &mut self.children {
            child.set_checked(value);
        }
    }

    pub(crate) fn collect_checked_files(&self, out: &mut Vec<usize>) {
        if let Some(idx) = self.file_index {
            if self.checked {
                out.push(idx);
            }
        }
        for child in &self.children {
            child.collect_checked_files(out);
        }
    }

    pub(crate) fn any_checked(&self) -> bool {
        if self.file_index.is_some() {
            return self.checked;
        }
        self.children.iter().any(|c| c.any_checked())
    }

    pub(crate) fn all_checked(&self) -> bool {
        if self.file_index.is_some() {
            return self.checked;
        }
        self.children.iter().all(|c| c.all_checked())
    }
}

pub(crate) fn build_file_tree(info: &ValidatedTorrentMetaV1Info<ByteBufOwned>) -> Vec<TreeNode> {
    let mut root = TreeNode::new(String::new(), true, 0, None);
    for (idx, file) in info.iter_file_details().enumerate() {
        // Arquivos de padding (BEP 47) não são relevantes para o usuário.
        if file.attrs().padding {
            continue;
        }
        insert_file(&mut root, &file.filename.to_vec(), file.len, idx);
    }
    root.children
}

fn insert_file(node: &mut TreeNode, components: &[String], size: u64, file_idx: usize) {
    let Some((name, rest)) = components.split_first() else {
        return;
    };
    if rest.is_empty() {
        node.children
            .push(TreeNode::new(name.clone(), false, size, Some(file_idx)));
        return;
    }

    let pos = match node
        .children
        .iter()
        .position(|c| c.is_dir && c.name == *name)
    {
        Some(pos) => pos,
        None => {
            node.children
                .push(TreeNode::new(name.clone(), true, 0, None));
            node.children.len() - 1
        }
    };
    let dir = &mut node.children[pos];
    dir.size += size;
    insert_file(dir, rest, size, file_idx);
}

pub(crate) fn render_tree(ui: &mut egui::Ui, node: &mut TreeNode) {
    if !node.is_dir {
        ui.horizontal(|ui| {
            ui.checkbox(&mut node.checked, "");
            ui.label(format!("📄 {}  ({})", node.name, human_bytes(node.size)));
        });
        return;
    }

    let id = ui.make_persistent_id(("folder", &node.name));
    egui::collapsing_header::CollapsingState::load_with_default_open(ui.ctx(), id, false)
        .show_header(ui, |ui| {
            let any = node.any_checked();
            let all = node.all_checked();
            let mut checked = all;
            let checkbox = egui::Checkbox::new(&mut checked, "").indeterminate(any && !all);
            if ui.add(checkbox).changed() {
                node.set_checked(checked);
            }
            ui.label(format!("📁 {}  ({})", node.name, human_bytes(node.size)));
        })
        .body(|ui| {
            for child in &mut node.children {
                render_tree(ui, child);
            }
        });
}