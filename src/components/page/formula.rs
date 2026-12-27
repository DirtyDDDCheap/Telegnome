//! LaTeX formulas, drawn with labels and boxes. GTK has nothing for them, and the notation
//! that people type in messages is small: symbols, scripts, fractions, roots and matrices.

use relm4::gtk;
use relm4::gtk::glib;
use relm4::gtk::prelude::*;

#[derive(Clone, Debug, PartialEq)]
enum Node {
    /// A letter, digit or sign; variables are italic.
    Symbol(String, bool),
    /// With the space around it.
    Operator(&'static str),
    Text(String),
    Bold(Box<Node>),
    Space(usize),
    Row(Vec<Node>),
    /// The line is missing in a binomial.
    Fraction(Box<Node>, Box<Node>, bool),
    Root(Option<Box<Node>>, Box<Node>),
    Script {
        base: Box<Node>,
        over: Option<Box<Node>>,
        under: Option<Box<Node>>,
    },
    /// ∑ and the like, with the limits above and below in a formula of its own.
    Big(&'static str),
    Fence(String, Box<Node>, String),
    Grid(Vec<Vec<Node>>, bool),
    /// With a combining mark.
    Accent(Box<Node>, char),
}

const SYMBOLS: &[(&str, &str)] = &[
    ("alpha", "α"),
    ("beta", "β"),
    ("gamma", "γ"),
    ("delta", "δ"),
    ("epsilon", "ϵ"),
    ("varepsilon", "ε"),
    ("zeta", "ζ"),
    ("eta", "η"),
    ("theta", "θ"),
    ("vartheta", "ϑ"),
    ("iota", "ι"),
    ("kappa", "κ"),
    ("lambda", "λ"),
    ("mu", "μ"),
    ("nu", "ν"),
    ("xi", "ξ"),
    ("pi", "π"),
    ("rho", "ρ"),
    ("sigma", "σ"),
    ("varsigma", "ς"),
    ("tau", "τ"),
    ("upsilon", "υ"),
    ("phi", "ϕ"),
    ("varphi", "φ"),
    ("chi", "χ"),
    ("psi", "ψ"),
    ("omega", "ω"),
    ("Gamma", "Γ"),
    ("Delta", "Δ"),
    ("Theta", "Θ"),
    ("Lambda", "Λ"),
    ("Xi", "Ξ"),
    ("Pi", "Π"),
    ("Sigma", "Σ"),
    ("Upsilon", "Υ"),
    ("Phi", "Φ"),
    ("Psi", "Ψ"),
    ("Omega", "Ω"),
    ("infty", "∞"),
    ("partial", "∂"),
    ("nabla", "∇"),
    ("hbar", "ℏ"),
    ("ell", "ℓ"),
    ("Re", "ℜ"),
    ("Im", "ℑ"),
    ("aleph", "ℵ"),
    ("emptyset", "∅"),
    ("varnothing", "∅"),
    ("forall", "∀"),
    ("exists", "∃"),
    ("nexists", "∄"),
    ("neg", "¬"),
    ("lnot", "¬"),
    ("angle", "∠"),
    ("triangle", "△"),
    ("degree", "°"),
    ("prime", "′"),
    ("ldots", "…"),
    ("dots", "…"),
    ("cdots", "⋯"),
    ("vdots", "⋮"),
    ("ddots", "⋱"),
    ("top", "⊤"),
    ("bot", "⊥"),
    ("star", "⋆"),
    ("bullet", "•"),
    ("langle", "⟨"),
    ("rangle", "⟩"),
    ("lfloor", "⌊"),
    ("rfloor", "⌋"),
    ("lceil", "⌈"),
    ("rceil", "⌉"),
    ("vert", "|"),
    ("Vert", "‖"),
    ("|", "‖"),
    ("{", "{"),
    ("}", "}"),
    ("%", "%"),
    ("$", "$"),
    ("#", "#"),
    ("&", "&"),
    ("_", "_"),
    ("backslash", "\\"),
];

const OPERATORS: &[(&str, &str)] = &[
    ("+", "+"),
    ("-", "−"),
    ("=", "="),
    ("<", "<"),
    (">", ">"),
    ("times", "×"),
    ("div", "÷"),
    ("cdot", "⋅"),
    ("pm", "±"),
    ("mp", "∓"),
    ("ast", "∗"),
    ("circ", "∘"),
    ("oplus", "⊕"),
    ("otimes", "⊗"),
    ("leq", "≤"),
    ("le", "≤"),
    ("geq", "≥"),
    ("ge", "≥"),
    ("neq", "≠"),
    ("ne", "≠"),
    ("ll", "≪"),
    ("gg", "≫"),
    ("approx", "≈"),
    ("equiv", "≡"),
    ("sim", "∼"),
    ("simeq", "≃"),
    ("cong", "≅"),
    ("propto", "∝"),
    ("in", "∈"),
    ("notin", "∉"),
    ("ni", "∋"),
    ("subset", "⊂"),
    ("subseteq", "⊆"),
    ("supset", "⊃"),
    ("supseteq", "⊇"),
    ("cup", "∪"),
    ("cap", "∩"),
    ("setminus", "∖"),
    ("land", "∧"),
    ("wedge", "∧"),
    ("lor", "∨"),
    ("vee", "∨"),
    ("perp", "⊥"),
    ("parallel", "∥"),
    ("mid", "∣"),
    ("to", "→"),
    ("rightarrow", "→"),
    ("leftarrow", "←"),
    ("gets", "←"),
    ("leftrightarrow", "↔"),
    ("Rightarrow", "⇒"),
    ("implies", "⟹"),
    ("Leftarrow", "⇐"),
    ("Leftrightarrow", "⇔"),
    ("iff", "⟺"),
    ("mapsto", "↦"),
    ("uparrow", "↑"),
    ("downarrow", "↓"),
    ("longrightarrow", "⟶"),
    ("rightleftharpoons", "⇌"),
];

const BIG: &[(&str, &str)] = &[
    ("sum", "∑"),
    ("prod", "∏"),
    ("coprod", "∐"),
    ("int", "∫"),
    ("iint", "∬"),
    ("iiint", "∭"),
    ("oint", "∮"),
    ("bigcup", "⋃"),
    ("bigcap", "⋂"),
    ("lim", "lim"),
    ("max", "max"),
    ("min", "min"),
    ("sup", "sup"),
    ("inf", "inf"),
    ("limsup", "lim sup"),
    ("liminf", "lim inf"),
    ("argmax", "arg max"),
    ("argmin", "arg min"),
];

const FUNCTIONS: &[&str] = &[
    "sin", "cos", "tan", "cot", "sec", "csc", "arcsin", "arccos", "arctan", "sinh", "cosh", "tanh",
    "log", "ln", "lg", "exp", "det", "dim", "ker", "deg", "gcd", "arg", "Pr", "hom",
];

const ACCENTS: &[(&str, char)] = &[
    ("hat", '\u{302}'),
    ("widehat", '\u{302}'),
    ("bar", '\u{304}'),
    ("overline", '\u{305}'),
    ("underline", '\u{332}'),
    ("vec", '\u{20d7}'),
    ("dot", '\u{307}'),
    ("ddot", '\u{308}'),
    ("tilde", '\u{303}'),
    ("widetilde", '\u{303}'),
];

const BLACKBOARD: &[(char, &str)] = &[
    ('C', "ℂ"),
    ('H', "ℍ"),
    ('N', "ℕ"),
    ('P', "ℙ"),
    ('Q', "ℚ"),
    ('R', "ℝ"),
    ('Z', "ℤ"),
    ('E', "𝔼"),
    ('F', "𝔽"),
];

fn find<T: Copy>(table: &[(&str, T)], name: &str) -> Option<T> {
    table
        .iter()
        .find(|(key, _)| *key == name)
        .map(|(_, value)| *value)
}

struct Parser {
    chars: Vec<char>,
    at: usize,
    depth: usize,
}

/// What ends a row, besides the end of the formula.
#[derive(Clone, Copy, PartialEq)]
enum End {
    Input,
    Brace,
    Bracket,
    Right,
    Cell,
}

/// Deeper formulas are refused, before they take the whole stack.
const MAX_DEPTH: usize = 32;

/// `None` for what isn't valid LaTeX, such as an open brace.
type Parsed<T> = Option<T>;

impl Parser {
    fn peek(&self) -> Option<char> {
        self.chars.get(self.at).copied()
    }

    fn skip_spaces(&mut self) {
        while self.peek().is_some_and(char::is_whitespace) {
            self.at += 1;
        }
    }

    fn take(&mut self, wanted: char) -> bool {
        self.skip_spaces();
        let is_there = self.peek() == Some(wanted);
        self.at += usize::from(is_there);
        is_there
    }

    /// The name after a backslash: letters, or one sign.
    fn command(&mut self) -> Parsed<String> {
        let start = self.at;
        while self.peek().is_some_and(|c| c.is_ascii_alphabetic()) {
            self.at += 1;
        }
        if self.at == start {
            self.peek()?;
            self.at += 1;
        }
        Some(self.chars[start..self.at].iter().collect())
    }

    fn looks_at(&self, command: &str) -> bool {
        let rest = &self.chars[self.at..];
        let name: Vec<char> = command.chars().collect();
        rest.first() == Some(&'\\')
            && rest[1..].starts_with(&name)
            && !(name[0].is_ascii_alphabetic()
                && rest
                    .get(name.len() + 1)
                    .is_some_and(|c| c.is_ascii_alphabetic()))
    }

    fn row(&mut self, end: End) -> Parsed<Node> {
        self.depth += 1;
        if self.depth > MAX_DEPTH {
            return None;
        }
        let mut nodes = Vec::new();
        loop {
            self.skip_spaces();
            let Some(c) = self.peek() else {
                if end != End::Input {
                    return None;
                }
                break;
            };
            match (end, c) {
                (End::Brace, '}') | (End::Bracket, ']') => {
                    self.at += 1;
                    break;
                }
                (End::Right, _) if self.looks_at("right") => break,
                (End::Cell, '&') => break,
                (End::Cell, _) if self.looks_at("\\") || self.looks_at("end") => break,
                (_, '}') => return None,
                (_, '^' | '_') => self.script(&mut nodes)?,
                _ => {
                    let node = self.node()?;
                    nodes.push(node);
                }
            }
        }
        self.depth -= 1;
        Some(if nodes.len() == 1 {
            nodes.remove(0)
        } else {
            Node::Row(nodes)
        })
    }

    fn script(&mut self, nodes: &mut Vec<Node>) -> Parsed<()> {
        let is_over = self.peek() == Some('^');
        self.at += 1;
        let script = Some(Box::new(self.argument()?));
        let previous = nodes.pop().unwrap_or(Node::Row(Vec::new()));
        let (base, mut over, mut under) = match previous {
            Node::Script { base, over, under } => (base, over, under),
            node => (Box::new(node), None, None),
        };
        let place = if is_over { &mut over } else { &mut under };
        if place.is_some() {
            return None;
        }
        *place = script;
        nodes.push(Node::Script { base, over, under });
        Some(())
    }

    /// What a command applies to: a group in braces or the next symbol.
    fn argument(&mut self) -> Parsed<Node> {
        if self.take('{') {
            return self.row(End::Brace);
        }
        match self.peek()? {
            '}' | '^' | '_' | '&' => None,
            c if c.is_ascii_digit() => {
                self.at += 1;
                Some(Node::Symbol(c.to_string(), false))
            }
            _ => self.node(),
        }
    }

    /// The plain text in braces.
    fn text(&mut self) -> Parsed<String> {
        if !self.take('{') {
            return None;
        }
        let mut depth = 1;
        let start = self.at;
        loop {
            match self.peek()? {
                '{' => depth += 1,
                '}' => depth -= 1,
                _ => {}
            }
            self.at += 1;
            if depth == 0 {
                return Some(self.chars[start..self.at - 1].iter().collect());
            }
        }
    }

    fn node(&mut self) -> Parsed<Node> {
        let c = self.peek()?;
        self.at += 1;
        Some(match c {
            '\\' => return self.after_backslash(),
            '{' => return self.row(End::Brace),
            '~' => Node::Space(1),
            '\'' => Node::Symbol("′".into(), false),
            '0'..='9' => {
                let start = self.at - 1;
                while let Some(next) = self.peek()
                    && (next.is_ascii_digit()
                        || matches!(next, '.' | ',')
                            && self
                                .chars
                                .get(self.at + 1)
                                .is_some_and(char::is_ascii_digit))
                {
                    self.at += 1;
                }
                Node::Symbol(self.chars[start..self.at].iter().collect(), false)
            }
            c if c.is_alphabetic() => Node::Symbol(c.into(), true),
            c => match find(OPERATORS, c.encode_utf8(&mut [0; 4])) {
                Some(sign) => Node::Operator(sign),
                None => Node::Symbol(c.into(), false),
            },
        })
    }

    fn after_backslash(&mut self) -> Parsed<Node> {
        let name = self.command()?;
        if let Some(symbol) = find(SYMBOLS, &name) {
            return Some(Node::Symbol(symbol.into(), false));
        }
        if let Some(sign) = find(OPERATORS, &name) {
            return Some(Node::Operator(sign));
        }
        if let Some(sign) = find(BIG, &name) {
            return Some(Node::Big(sign));
        }
        if FUNCTIONS.contains(&name.as_str()) {
            return Some(Node::Text(name));
        }
        if let Some(mark) = find(ACCENTS, &name) {
            return Some(Node::Accent(Box::new(self.argument()?), mark));
        }
        Some(match name.as_str() {
            "frac" | "dfrac" | "tfrac" | "cfrac" => {
                Node::Fraction(Box::new(self.argument()?), Box::new(self.argument()?), true)
            }
            "binom" | "dbinom" | "tbinom" => {
                let (over, under) = (self.argument()?, self.argument()?);
                let pair = Node::Fraction(Box::new(over), Box::new(under), false);
                Node::Fence("(".into(), Box::new(pair), ")".into())
            }
            "sqrt" => {
                let degree = if self.take('[') {
                    Some(Box::new(self.row(End::Bracket)?))
                } else {
                    None
                };
                Node::Root(degree, Box::new(self.argument()?))
            }
            "text" | "mathrm" | "textrm" | "operatorname" | "mathsf" | "mathtt" | "mathcal"
            | "mathfrak" | "mathscr" | "textit" => Node::Text(self.text()?),
            "mathbf" | "boldsymbol" | "bm" | "textbf" => Node::Bold(Box::new(self.argument()?)),
            "mathit" => return self.argument(),
            "mathbb" => {
                let letters = self.text()?;
                let letter = |c: char| {
                    let found = BLACKBOARD.iter().find(|(plain, _)| *plain == c);
                    found.map_or_else(|| c.to_string(), |(_, letter)| (*letter).to_owned())
                };
                Node::Text(letters.chars().map(letter).collect())
            }
            "left" => {
                let left = self.delimiter()?;
                let body = self.row(End::Right)?;
                self.at += "\\right".len();
                Node::Fence(left, Box::new(body), self.delimiter()?)
            }
            "begin" => return self.environment(),
            "," | ":" | ";" | " " | "thinspace" => Node::Space(1),
            "quad" => Node::Space(4),
            "qquad" => Node::Space(8),
            "!" | "displaystyle" | "textstyle" | "limits" | "nolimits" | "big" | "Big" | "bigg"
            | "Bigg" | "bigl" | "bigr" | "Bigl" | "Bigr" => Node::Row(Vec::new()),
            "\\" => Node::Space(4),
            _ => return None,
        })
    }

    /// After `\left` or `\right`; a point stands for none.
    fn delimiter(&mut self) -> Parsed<String> {
        self.skip_spaces();
        let c = self.peek()?;
        self.at += 1;
        match c {
            '.' => Some(String::new()),
            '\\' => {
                let name = self.command()?;
                find(SYMBOLS, &name).map(str::to_owned)
            }
            c => Some(c.into()),
        }
    }

    fn environment(&mut self) -> Parsed<Node> {
        let name = self.text()?;
        if name == "array" {
            // The alignment of the columns.
            self.text()?;
        }
        let (left, right) = match name.trim_end_matches('*') {
            "matrix" | "smallmatrix" | "array" | "aligned" | "align" | "gathered" | "gather"
            | "split" | "equation" => ("", ""),
            "pmatrix" => ("(", ")"),
            "bmatrix" => ("[", "]"),
            "Bmatrix" => ("{", "}"),
            "vmatrix" => ("|", "|"),
            "Vmatrix" => ("‖", "‖"),
            "cases" => ("{", ""),
            _ => return None,
        };
        let is_aligned = name.contains("align") || name == "split";
        let mut rows = vec![Vec::new()];
        loop {
            let cell = self.row(End::Cell)?;
            rows.last_mut()?.push(cell);
            if self.take('&') {
                continue;
            }
            if self.looks_at("end") {
                self.at += "\\end".len();
                self.text()?;
                break;
            }
            self.at += "\\\\".len();
            rows.push(Vec::new());
        }
        let is_empty =
            |row: &Vec<Node>| matches!(row.as_slice(), [Node::Row(nodes)] if nodes.is_empty());
        if rows.len() > 1 && rows.last().is_some_and(is_empty) {
            rows.pop();
        }
        let grid = Node::Grid(rows, is_aligned);
        Some(if left.is_empty() {
            grid
        } else {
            Node::Fence(left.into(), Box::new(grid), right.into())
        })
    }
}

fn parse(latex: &str) -> Option<Node> {
    let mut parser = Parser {
        chars: latex.trim().chars().collect(),
        at: 0,
        depth: 0,
    };
    let node = parser.row(End::Input)?;
    Some(node).filter(|node| *node != Node::Row(Vec::new()))
}

pub fn is_valid(latex: &str) -> bool {
    parse(latex).is_some()
}

/// On one line, for a formula inside a text; the source when it isn't valid.
pub fn markup(latex: &str) -> String {
    parse(latex).map_or_else(
        || glib::markup_escape_text(latex).into(),
        |node| inline(&node),
    )
}

/// A formula on its own; `None` when it isn't valid.
pub fn widget(latex: &str) -> Option<gtk::Widget> {
    let formula = build(&parse(latex)?);
    let root = gtk::Box::builder()
        .css_classes(["formula"])
        .halign(gtk::Align::Center)
        .build();
    root.append(&formula);
    root.update_property(&[gtk::accessible::Property::Label(latex)]);
    Some(root.upcast())
}

fn inline(node: &Node) -> String {
    let escape = |text: &str| String::from(glib::markup_escape_text(text));
    match node {
        Node::Symbol(symbol, true) => format!("<i>{}</i>", escape(symbol)),
        Node::Symbol(symbol, false) => escape(symbol),
        Node::Operator(sign) => format!("\u{2009}{}\u{2009}", escape(sign)),
        Node::Text(text) => escape(text),
        Node::Big(sign) => format!("{sign}\u{2009}"),
        Node::Bold(inner) => format!("<b>{}</b>", inline(inner)),
        Node::Space(count) => "\u{2005}".repeat(*count),
        Node::Row(nodes) => {
            let mut row = String::new();
            for (index, node) in nodes.iter().enumerate() {
                let is_sign = |node: Option<&Node>| {
                    matches!(node, None | Some(Node::Operator(_) | Node::Big(_)))
                };
                match node {
                    // A minus before a number, not between two.
                    Node::Operator(sign) if is_sign(index.checked_sub(1).map(|i| &nodes[i])) => {
                        row.push_str(&escape(sign));
                    }
                    Node::Text(_) if index > 0 && !is_sign(Some(&nodes[index - 1])) => {
                        row.push('\u{2009}');
                        row.push_str(&inline(node));
                    }
                    node => row.push_str(&inline(node)),
                }
                let is_function =
                    matches!(node, Node::Text(name) if FUNCTIONS.contains(&name.as_str()));
                if is_function && index + 1 < nodes.len() {
                    row.push('\u{2009}');
                }
            }
            row
        }
        Node::Fraction(over, under, has_line) => {
            let sign = if *has_line { "/" } else { " " };
            format!("{}{sign}{}", grouped(over), grouped(under))
        }
        Node::Root(degree, body) => {
            let degree = degree
                .as_ref()
                .map(|degree| format!("<sup>{}</sup>", inline(degree)));
            format!("{}√{}", degree.unwrap_or_default(), grouped(body))
        }
        Node::Script { base, over, under } => {
            let mut text = inline(base).trim_end_matches('\u{2009}').to_owned();
            for (tag, script) in [("sub", under), ("sup", over)] {
                if let Some(script) = script {
                    text.push_str(&format!("<{tag}>{}</{tag}>", inline(script)));
                }
            }
            if matches!(**base, Node::Big(_)) {
                text.push('\u{2009}');
            }
            text
        }
        Node::Fence(left, body, right) => {
            format!("{}{}{}", escape(left), inline(body), escape(right))
        }
        Node::Grid(rows, _) => {
            let row = |cells: &Vec<Node>| cells.iter().map(inline).collect::<Vec<_>>().join(", ");
            rows.iter().map(row).collect::<Vec<_>>().join("; ")
        }
        Node::Accent(body, mark) => match &**body {
            Node::Symbol(symbol, is_italic) => {
                let marked: String = symbol.chars().flat_map(|c| [c, *mark]).collect();
                inline(&Node::Symbol(marked, *is_italic))
            }
            body => inline(body),
        },
    }
}

/// In parentheses when it has more than one part.
fn grouped(node: &Node) -> String {
    match node {
        Node::Row(_) | Node::Fraction(..) => format!("({})", inline(node)),
        node => inline(node),
    }
}

/// Fits in a line of text without looking worse.
fn is_flat(node: &Node) -> bool {
    match node {
        Node::Symbol(..) | Node::Operator(_) | Node::Text(_) | Node::Space(_) => true,
        Node::Bold(inner) | Node::Accent(inner, _) => is_flat(inner),
        Node::Row(nodes) => nodes.iter().all(is_flat),
        Node::Script { base, over, under } => {
            let is_flat = |script: &Option<Box<Node>>| script.as_ref().is_none_or(|s| is_flat(s));
            self::is_flat(base)
                && (over.is_none() || under.is_none())
                && is_flat(over)
                && is_flat(under)
        }
        Node::Fence(_, body, _) => is_flat(body),
        Node::Fraction(..) | Node::Root(..) | Node::Big(_) | Node::Grid(..) => false,
    }
}

fn build(node: &Node) -> gtk::Widget {
    if is_flat(node) {
        return label(&inline(node), &[]).upcast();
    }
    match node {
        Node::Row(nodes) => {
            let row = line();
            // What is flat between two others stays one text, for its spaces.
            for part in nodes.chunk_by(|a, b| is_flat(a) == is_flat(b)) {
                if is_flat(&part[0]) {
                    let mut text = inline(&Node::Row(part.to_vec()));
                    if let Node::Operator(sign) = &part[0]
                        && !std::ptr::eq(&part[0], &nodes[0])
                    {
                        let sign = glib::markup_escape_text(sign);
                        text = format!("\u{2009}{sign}\u{2009}{}", &text[sign.len()..]);
                    }
                    row.append(&label(&text, &[]));
                } else {
                    part.iter().for_each(|node| row.append(&build(node)));
                }
            }
            row.upcast()
        }
        Node::Fraction(over, under, has_line) => {
            let fraction = gtk::Box::builder()
                .orientation(gtk::Orientation::Vertical)
                .valign(gtk::Align::Center)
                .margin_start(2)
                .margin_end(2)
                .build();
            for (index, part) in [over, under].into_iter().enumerate() {
                if index == 1 && *has_line {
                    let line = gtk::Box::builder().css_classes(["fraction-line"]).build();
                    fraction.append(&line);
                }
                let part = build(part);
                part.set_halign(gtk::Align::Center);
                part.set_margin_start(3);
                part.set_margin_end(3);
                fraction.append(&part);
            }
            fraction.upcast()
        }
        Node::Root(degree, body) => {
            let root = line();
            if let Some(degree) = degree {
                let degree = label(&inline(degree), &["script"]);
                degree.set_valign(gtk::Align::Start);
                root.append(&degree);
            }
            let content = gtk::Box::builder().css_classes(["root"]).build();
            content.append(&build(body));
            root.append(&stretched("√", &content));
            root.append(&content);
            root.upcast()
        }
        Node::Script { base, over, under } => {
            let small = |script: &Option<Box<Node>>| {
                let script = script.as_ref().map(|script| build(script));
                let script = script.unwrap_or_else(|| label("", &[]).upcast());
                script.add_css_class("script");
                script
            };
            let is_limits = matches!(**base, Node::Big(sign) if !"∫∬∭∮".contains(sign));
            if is_limits {
                let column = gtk::Box::builder()
                    .orientation(gtk::Orientation::Vertical)
                    .valign(gtk::Align::Center)
                    .margin_end(3)
                    .build();
                // Both halves are as high, so that the sign stays on the line.
                let sizes = gtk::SizeGroup::new(gtk::SizeGroupMode::Vertical);
                for (index, script) in [over, under].into_iter().enumerate() {
                    if index == 1 {
                        column.append(&build(base));
                    }
                    let script = small(script);
                    script.set_halign(gtk::Align::Center);
                    sizes.add_widget(&script);
                    column.append(&script);
                }
                return column.upcast();
            }
            let row = line();
            row.append(&build(base));
            let scripts = gtk::Box::builder()
                .orientation(gtk::Orientation::Vertical)
                .homogeneous(true)
                .margin_end(2)
                .build();
            for script in [over, under] {
                let script = small(script);
                script.set_halign(gtk::Align::Start);
                scripts.append(&script);
            }
            row.append(&scripts);
            row.upcast()
        }
        Node::Big(sign) if sign.is_ascii() => label(sign, &[]).upcast(),
        Node::Big(sign) => label(sign, &["big"]).upcast(),
        Node::Fence(left, body, right) => {
            let fence = line();
            let body = build(body);
            fence.append(&stretched(left, &body));
            fence.append(&body);
            fence.append(&stretched(right, &body));
            fence.upcast()
        }
        Node::Grid(rows, is_aligned) => {
            let grid = gtk::Grid::builder()
                .row_spacing(4)
                .column_spacing(if *is_aligned { 0 } else { 14 })
                .valign(gtk::Align::Center)
                .build();
            for (row, cells) in (0..).zip(rows) {
                for (column, cell) in (0..).zip(cells) {
                    let cell = build(cell);
                    cell.set_halign(match (is_aligned, column % 2) {
                        (true, 0) => gtk::Align::End,
                        (true, _) => gtk::Align::Start,
                        (false, _) => gtk::Align::Center,
                    });
                    grid.attach(&cell, column, row, 1, 1);
                }
            }
            grid.upcast()
        }
        Node::Bold(inner) => build(inner),
        node => label(&inline(node), &[]).upcast(),
    }
}

fn line() -> gtk::Box {
    gtk::Box::builder().valign(gtk::Align::Center).build()
}

fn label(markup: &str, classes: &[&str]) -> gtk::Label {
    let label = gtk::Label::builder()
        .use_markup(true)
        .label(markup)
        .css_classes(classes)
        .valign(gtk::Align::Center)
        .build();
    label.set_can_target(false);
    label
}

/// A sign as high as what it stands beside.
fn stretched(sign: &str, beside: &impl IsA<gtk::Widget>) -> gtk::Label {
    let height = |widget: &gtk::Widget| widget.measure(gtk::Orientation::Vertical, -1).1;
    let shown = label(&glib::markup_escape_text(sign), &[]);
    let (own, wanted) = (height(shown.upcast_ref()), height(beside.upcast_ref()));
    if own > 0 && wanted > own {
        let percent = (100 * wanted / own).min(400);
        // Thinner than the sign alone would become.
        shown.set_markup(&format!(
            "<span size=\"{percent}%\" weight=\"300\" line_height=\"0.8\">{}</span>",
            glib::markup_escape_text(sign)
        ));
    }
    shown
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formulas_in_a_line() {
        for (latex, shown) in [
            (
                "E=mc^2",
                "<i>E</i>\u{2009}=\u{2009}<i>m</i><i>c</i><sup>2</sup>",
            ),
            ("-1", "−1"),
            (r"\frac{a+b}{2}", "(<i>a</i>\u{2009}+\u{2009}<i>b</i>)/2"),
            (r"\sqrt[3]{x}", "<sup>3</sup>√<i>x</i>"),
            (
                r"x_{ij}^2",
                "<i>x</i><sub><i>i</i><i>j</i></sub><sup>2</sup>",
            ),
            (r"\begin{pmatrix}1&2\\3&4\end{pmatrix}", "(1, 2; 3, 4)"),
            (r"a \leq 3.14", "<i>a</i>\u{2009}≤\u{2009}3.14"),
            (r"\text{if } x", "if <i>x</i>"),
        ] {
            assert_eq!(markup(latex), shown, "{latex}");
        }
    }

    #[test]
    fn what_is_not_a_formula_is_shown_as_it_is() {
        for latex in [
            r"\frac{1}{",
            "a}",
            "x^",
            r"\nonsense",
            "x^2^3",
            r"\left( x",
            "",
        ] {
            assert!(!is_valid(latex), "{latex}");
        }
        assert_eq!(markup("a}<"), "a}&lt;");
        assert!(!is_valid(&"{".repeat(100_000)));
    }
}
