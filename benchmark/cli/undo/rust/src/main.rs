#[derive(Clone)]
enum Edit {
    Typed(usize, String),
    Cut(usize, String),
    Moved(usize, usize),
}

impl Edit {
    fn turned(&self) -> Edit {
        match self {
            Edit::Typed(at, text) => Edit::Cut(*at, text.clone()),
            Edit::Cut(at, text) => Edit::Typed(*at, text.clone()),
            Edit::Moved(from, to) => Edit::Moved(*to, *from),
        }
    }
}

#[derive(Default)]
struct Editor {
    done: Vec<Edit>,
    undone: Vec<Edit>,
    cursor: usize,
    text: String,
}

impl Editor {
    fn run(&mut self, edit: Edit) {
        self.apply(&edit);
        self.done.push(edit);
        self.undone.clear();
    }

    fn undo(&mut self) {
        if let Some(edit) = self.done.pop() {
            self.apply(&edit.turned());
            self.undone.push(edit);
        }
    }

    fn redo(&mut self) {
        if let Some(edit) = self.undone.pop() {
            self.apply(&edit);
            self.done.push(edit);
        }
    }

    fn cut(&self, at: usize, length: usize) -> Edit {
        Edit::Cut(at, self.text[at..at + length].to_string())
    }

    fn apply(&mut self, edit: &Edit) {
        match edit {
            Edit::Typed(at, text) => self.text.insert_str(*at, text),
            Edit::Cut(at, text) => self.text.replace_range(*at..*at + text.len(), ""),
            Edit::Moved(_, to) => self.cursor = *to,
        }
    }
}

fn main() {
    let words = ["over ", "the ", "bridge ", "and ", "back ", "again "];
    let mut editor = Editor::default();
    let mut seed = 4usize;
    for _ in 0..60000 {
        seed = seed * 16807 % 2147483647;
        let length = editor.text.len();
        let at = if length == 0 { 0 } else { seed / 16 % length };
        match seed % 10 {
            0..=3 => editor.run(Edit::Typed(at, words[seed / 1024 % 6].to_string())),
            4 | 5 => editor.run(editor.cut(at, (length - at).min(6))),
            6 => editor.run(Edit::Moved(editor.cursor, at)),
            7 | 8 => editor.undo(),
            _ => editor.redo(),
        }
    }
    println!("{} steps, {} letters", editor.done.len(), editor.text.len());
    println!("{}", &editor.text[..60]);
}
