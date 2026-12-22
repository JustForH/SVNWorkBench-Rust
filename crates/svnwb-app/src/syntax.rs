//! 只读“查看内容”弹窗的轻量语法高亮分词。
//!
//! 按文件扩展名（必要时结合首行 shebang）识别语言，输出排序、互不重叠且位于
//! UTF-8 字符边界的字节范围及 token 类型。分词不依赖 CPUI，可直接单元测试；
//! 配色由 [`crate::theme::syntax_colors`] 从主题色板派生。

use std::ops::Range;

use svnwb_core::urlutil::decode_svn_url;

/// 支持的语法高亮语言。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Language {
    C,
    Cpp,
    Python,
    Rust,
    Java,
    Go,
    JavaScript,
    TypeScript,
    CSharp,
    Kotlin,
    Swift,
    Shell,
    Json,
    Xml,
    Html,
    Css,
    Sql,
    Yaml,
    Toml,
    Ini,
}

/// token 语义类型；对应的前景色由界面主题决定。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TokenKind {
    Comment,
    Keyword,
    Type,
    String,
    Number,
    Constant,
    Function,
    Macro,
    Property,
    Tag,
}

/// 一段带语义类型的字节范围。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Token {
    pub range: Range<usize>,
    pub kind: TokenKind,
}

/// 按 URL 文件名/扩展名识别语言；无法识别时再查看首行 shebang。
pub fn language_for_url(url: &str, text: &str) -> Option<Language> {
    let decoded = decode_svn_url(url);
    let path = decoded.split(['?', '#']).next().unwrap_or(&decoded);
    let name = path
        .trim_end_matches('/')
        .rsplit('/')
        .next()
        .unwrap_or(path);
    let lower = name.to_ascii_lowercase();
    if let Some((_, ext)) = lower.rsplit_once('.')
        && let Some(language) = language_from_extension(ext)
    {
        return Some(language);
    }
    if let Some(language) = language_from_name(&lower) {
        return Some(language);
    }
    language_from_shebang(text)
}

fn language_from_extension(ext: &str) -> Option<Language> {
    Some(match ext {
        "c" => Language::C,
        "h" | "cc" | "cpp" | "cxx" | "c++" | "hh" | "hpp" | "hxx" | "h++" | "ipp" | "tpp"
        | "inl" | "ino" => Language::Cpp,
        "py" | "pyw" | "pyi" | "pyx" | "pxd" => Language::Python,
        "rs" => Language::Rust,
        "java" => Language::Java,
        "go" => Language::Go,
        "js" | "mjs" | "cjs" | "jsx" => Language::JavaScript,
        "ts" | "mts" | "cts" | "tsx" => Language::TypeScript,
        "cs" => Language::CSharp,
        "kt" | "kts" => Language::Kotlin,
        "swift" => Language::Swift,
        "sh" | "bash" | "zsh" | "ksh" | "ash" | "dash" | "fish" => Language::Shell,
        "json" | "jsonc" | "geojson" | "webmanifest" => Language::Json,
        "xml" | "xsl" | "xslt" | "xsd" | "svg" | "plist" | "csproj" | "vbproj" | "fsproj"
        | "vcxproj" | "props" | "targets" | "xaml" | "resx" | "nuspec" | "xul" => Language::Xml,
        "html" | "htm" | "xhtml" | "shtml" => Language::Html,
        "css" | "scss" | "sass" | "less" => Language::Css,
        "sql" | "psql" | "mysql" => Language::Sql,
        "yml" | "yaml" => Language::Yaml,
        "toml" => Language::Toml,
        "ini" | "cfg" | "conf" | "properties" => Language::Ini,
        _ => return None,
    })
}

fn language_from_name(name: &str) -> Option<Language> {
    Some(match name {
        ".bashrc" | ".bash_profile" | ".bash_login" | ".bash_logout" | ".profile" | ".zshrc"
        | ".zprofile" | ".zlogin" | ".zlogout" | ".kshrc" | ".ashrc" | "pkgbuild" | "apkbuild" => {
            Language::Shell
        }
        ".editorconfig" => Language::Ini,
        _ => return None,
    })
}

fn language_from_shebang(text: &str) -> Option<Language> {
    let first = text.lines().next()?;
    let line = first.strip_prefix("#!")?.trim();
    let mut words = line.split_whitespace();
    let first_word = words.next()?;
    let mut interpreter = first_word.rsplit('/').next().unwrap_or(first_word);
    if interpreter == "env" {
        interpreter = words
            .find(|word| !word.starts_with('-') && !word.contains('='))?
            .rsplit('/')
            .next()
            .unwrap_or("");
    }
    let interpreter = interpreter.to_ascii_lowercase();
    if interpreter.starts_with("python") {
        Some(Language::Python)
    } else if matches!(interpreter.as_str(), "node" | "nodejs" | "deno" | "bun") {
        Some(Language::JavaScript)
    } else if matches!(
        interpreter.as_str(),
        "sh" | "bash" | "zsh" | "dash" | "ksh" | "ash" | "fish"
    ) {
        Some(Language::Shell)
    } else {
        None
    }
}

/// 从 `range` 中扣除按起点排序、互不重叠的 `excluded` 区间，返回剩余片段。
pub fn subtract_ranges(range: Range<usize>, excluded: &[Range<usize>]) -> Vec<Range<usize>> {
    let mut out = Vec::new();
    let mut cursor = range.start;
    for excluded in excluded {
        if excluded.end <= cursor {
            continue;
        }
        if excluded.start >= range.end {
            break;
        }
        let cut_start = excluded.start.max(cursor);
        if cut_start > cursor {
            out.push(cursor..cut_start.min(range.end));
        }
        cursor = excluded.end.min(range.end).max(cursor);
        if cursor >= range.end {
            break;
        }
    }
    if cursor < range.end {
        out.push(cursor..range.end);
    }
    out
}

fn is_word_start(b: u8) -> bool {
    b.is_ascii_alphabetic() || b == b'_' || b >= 0x80
}

fn is_word_char(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_' || b >= 0x80
}

fn word_in_ci(list: &[&str], word: &str) -> bool {
    list.iter().any(|item| item.eq_ignore_ascii_case(word))
}

struct Lexer<'a> {
    text: &'a str,
    bytes: &'a [u8],
    pos: usize,
    tokens: Vec<Token>,
}

impl<'a> Lexer<'a> {
    fn new(text: &'a str) -> Self {
        Self {
            text,
            bytes: text.as_bytes(),
            pos: 0,
            tokens: Vec::new(),
        }
    }

    fn at_end(&self) -> bool {
        self.pos >= self.bytes.len()
    }

    fn peek(&self) -> Option<u8> {
        self.bytes.get(self.pos).copied()
    }

    fn peek_at(&self, offset: usize) -> Option<u8> {
        self.pos
            .checked_add(offset)
            .and_then(|at| self.bytes.get(at).copied())
    }

    fn starts_with(&self, text: &str) -> bool {
        self.bytes[self.pos..].starts_with(text.as_bytes())
    }

    fn push(&mut self, start: usize, end: usize, kind: TokenKind) {
        if start >= end {
            return;
        }
        if let Some(last) = self.tokens.last_mut()
            && last.kind == kind
            && last.range.end == start
        {
            last.range.end = end;
            return;
        }
        self.tokens.push(Token {
            range: start..end,
            kind,
        });
    }

    fn skip_spaces(&mut self) {
        while matches!(self.peek(), Some(b' ' | b'\t')) {
            self.pos += 1;
        }
    }

    fn at_line_start(&self) -> bool {
        let mut i = self.pos;
        while i > 0 {
            match self.bytes[i - 1] {
                b'\n' | b'\r' => return true,
                b' ' | b'\t' => i -= 1,
                _ => return false,
            }
        }
        true
    }

    fn next_non_space_byte_at(&self, mut at: usize) -> Option<u8> {
        while let Some(&byte) = self.bytes.get(at) {
            if matches!(byte, b' ' | b'\t') {
                at += 1;
            } else {
                return Some(byte);
            }
        }
        None
    }

    fn next_non_ws_byte_at(&self, mut at: usize) -> Option<u8> {
        while let Some(&byte) = self.bytes.get(at) {
            if byte.is_ascii_whitespace() {
                at += 1;
            } else {
                return Some(byte);
            }
        }
        None
    }

    fn line_comment(&mut self, start: usize, kind: TokenKind) {
        while let Some(byte) = self.peek() {
            if byte == b'\n' {
                break;
            }
            self.pos += 1;
        }
        self.push(start, self.pos, kind);
    }

    fn block_comment(&mut self, start: usize, nested: bool, kind: TokenKind) {
        self.pos += 2;
        let mut depth = 1usize;
        while !self.at_end() && depth > 0 {
            if self.starts_with("*/") {
                self.pos += 2;
                depth -= 1;
            } else if nested && self.starts_with("/*") {
                self.pos += 2;
                depth += 1;
            } else {
                self.pos += 1;
            }
        }
        self.push(start, self.pos, kind);
    }

    fn scan_string(
        &mut self,
        quote: u8,
        escapes: bool,
        doubled: bool,
        allow_newline: bool,
    ) -> usize {
        debug_assert_eq!(self.peek(), Some(quote));
        self.pos += 1;
        while let Some(byte) = self.peek() {
            if doubled && byte == quote && self.peek_at(1) == Some(quote) {
                self.pos += 2;
                continue;
            }
            if byte == quote {
                self.pos += 1;
                break;
            }
            if escapes && byte == b'\\' {
                self.pos += 1;
                if self.pos < self.bytes.len() {
                    self.pos += 1;
                }
                continue;
            }
            if !allow_newline && matches!(byte, b'\n' | b'\r') {
                break;
            }
            self.pos += 1;
        }
        self.pos
    }

    fn string(
        &mut self,
        start: usize,
        quote: u8,
        escapes: bool,
        doubled: bool,
        allow_newline: bool,
        kind: TokenKind,
    ) {
        let end = self.scan_string(quote, escapes, doubled, allow_newline);
        self.push(start, end, kind);
    }

    fn scan_word(&mut self) -> (usize, usize) {
        let start = self.pos;
        while let Some(byte) = self.peek() {
            if is_word_char(byte) {
                self.pos += 1;
            } else {
                break;
            }
        }
        (start, self.pos)
    }

    fn scan_number(
        &mut self,
        start: usize,
        allow_dot: bool,
        allow_bases: bool,
        allow_suffix: bool,
    ) {
        if allow_bases
            && self.bytes.get(self.pos) == Some(&b'0')
            && let Some(&prefix) = self.bytes.get(self.pos + 1)
            && matches!(prefix, b'x' | b'X' | b'b' | b'B' | b'o' | b'O')
        {
            self.pos += 2;
            while let Some(&byte) = self.bytes.get(self.pos) {
                if byte.is_ascii_alphanumeric() || byte == b'_' {
                    self.pos += 1;
                } else {
                    break;
                }
            }
            self.push(start, self.pos, TokenKind::Number);
            return;
        }
        while let Some(&byte) = self.bytes.get(self.pos) {
            if byte.is_ascii_digit() || byte == b'_' {
                self.pos += 1;
            } else {
                break;
            }
        }
        if allow_dot
            && self.bytes.get(self.pos) == Some(&b'.')
            && self.bytes.get(self.pos + 1).is_some_and(u8::is_ascii_digit)
        {
            self.pos += 1;
            while let Some(&byte) = self.bytes.get(self.pos) {
                if byte.is_ascii_digit() || byte == b'_' {
                    self.pos += 1;
                } else {
                    break;
                }
            }
        }
        if matches!(self.bytes.get(self.pos), Some(b'e' | b'E')) {
            let mut at = self.pos + 1;
            if matches!(self.bytes.get(at), Some(b'+' | b'-')) {
                at += 1;
            }
            if self.bytes.get(at).is_some_and(u8::is_ascii_digit) {
                self.pos = at;
                while let Some(&byte) = self.bytes.get(self.pos) {
                    if byte.is_ascii_digit() || byte == b'_' {
                        self.pos += 1;
                    } else {
                        break;
                    }
                }
            }
        }
        if allow_suffix {
            while let Some(&byte) = self.bytes.get(self.pos) {
                if byte.is_ascii_alphabetic() || byte == b'_' || byte == b'%' {
                    self.pos += 1;
                } else {
                    break;
                }
            }
        }
        self.push(start, self.pos, TokenKind::Number);
    }
}

/// 对文本分词；未识别的文本传 `None` 时返回空列表。
pub fn tokenize(language: Option<Language>, text: &str) -> Vec<Token> {
    let Some(language) = language else {
        return Vec::new();
    };
    let mut lexer = Lexer::new(text);
    match language {
        Language::Python => lex_python(&mut lexer),
        Language::Rust => lex_clike(&mut lexer, Language::Rust),
        Language::Shell => lex_shell(&mut lexer),
        Language::Json => lex_json(&mut lexer),
        Language::Xml | Language::Html => lex_markup(&mut lexer),
        Language::Css => lex_css(&mut lexer),
        Language::Sql => lex_sql(&mut lexer),
        Language::Yaml => lex_yaml(&mut lexer),
        Language::Toml => lex_toml(&mut lexer),
        Language::Ini => lex_ini(&mut lexer),
        other => lex_clike(&mut lexer, other),
    }
    lexer.tokens
}

const C_KEYWORDS: &[&str] = &[
    "auto",
    "break",
    "case",
    "const",
    "continue",
    "default",
    "do",
    "else",
    "enum",
    "extern",
    "for",
    "goto",
    "if",
    "inline",
    "register",
    "restrict",
    "return",
    "sizeof",
    "static",
    "struct",
    "switch",
    "typedef",
    "union",
    "volatile",
    "while",
    "_Alignas",
    "_Alignof",
    "_Atomic",
    "_Generic",
    "_Imaginary",
    "_Noreturn",
    "_Static_assert",
    "_Thread_local",
    "asm",
];

const C_TYPES: &[&str] = &[
    "void",
    "char",
    "short",
    "int",
    "long",
    "float",
    "double",
    "signed",
    "unsigned",
    "bool",
    "_Bool",
    "_Complex",
    "size_t",
    "ssize_t",
    "ptrdiff_t",
    "intptr_t",
    "uintptr_t",
    "int8_t",
    "int16_t",
    "int32_t",
    "int64_t",
    "uint8_t",
    "uint16_t",
    "uint32_t",
    "uint64_t",
    "FILE",
];

const C_CONSTANTS: &[&str] = &["NULL", "true", "false", "EOF"];

const CPP_KEYWORDS: &[&str] = &[
    "alignas",
    "alignof",
    "and",
    "and_eq",
    "asm",
    "bitand",
    "bitor",
    "catch",
    "class",
    "compl",
    "concept",
    "const_cast",
    "consteval",
    "constexpr",
    "constinit",
    "co_await",
    "co_return",
    "co_yield",
    "decltype",
    "delete",
    "dynamic_cast",
    "explicit",
    "export",
    "extern",
    "final",
    "friend",
    "mutable",
    "namespace",
    "new",
    "noexcept",
    "not",
    "not_eq",
    "operator",
    "or",
    "or_eq",
    "override",
    "private",
    "protected",
    "public",
    "reinterpret_cast",
    "requires",
    "static_assert",
    "static_cast",
    "template",
    "this",
    "thread_local",
    "throw",
    "try",
    "typeid",
    "typename",
    "using",
    "virtual",
    "xor",
    "xor_eq",
    "import",
    "module",
];

const CPP_TYPES: &[&str] = &[
    "void",
    "char",
    "short",
    "int",
    "long",
    "float",
    "double",
    "signed",
    "unsigned",
    "bool",
    "wchar_t",
    "char8_t",
    "char16_t",
    "char32_t",
    "size_t",
    "ssize_t",
    "ptrdiff_t",
    "std",
    "string",
    "wstring",
    "string_view",
    "vector",
    "array",
    "deque",
    "list",
    "forward_list",
    "map",
    "unordered_map",
    "multimap",
    "set",
    "unordered_set",
    "multiset",
    "pair",
    "tuple",
    "optional",
    "variant",
    "any",
    "unique_ptr",
    "shared_ptr",
    "weak_ptr",
    "function",
    "thread",
    "mutex",
    "recursive_mutex",
    "atomic",
    "condition_variable",
    "ostream",
    "istream",
    "iostream",
    "fstream",
    "stringstream",
    "int8_t",
    "int16_t",
    "int32_t",
    "int64_t",
    "uint8_t",
    "uint16_t",
    "uint32_t",
    "uint64_t",
    "FILE",
];

const CPP_CONSTANTS: &[&str] = &["NULL", "true", "false", "nullptr"];

const JAVA_KEYWORDS: &[&str] = &[
    "abstract",
    "assert",
    "break",
    "case",
    "catch",
    "class",
    "const",
    "continue",
    "default",
    "do",
    "else",
    "enum",
    "extends",
    "final",
    "finally",
    "for",
    "goto",
    "if",
    "implements",
    "import",
    "instanceof",
    "interface",
    "native",
    "new",
    "package",
    "private",
    "protected",
    "public",
    "return",
    "static",
    "strictfp",
    "super",
    "switch",
    "synchronized",
    "this",
    "throw",
    "throws",
    "transient",
    "try",
    "volatile",
    "while",
    "var",
    "record",
    "sealed",
    "permits",
    "yield",
    "module",
    "open",
    "opens",
    "requires",
    "exports",
    "uses",
    "provides",
    "to",
    "with",
];

const JAVA_TYPES: &[&str] = &[
    "boolean",
    "byte",
    "char",
    "double",
    "float",
    "int",
    "long",
    "short",
    "void",
    "String",
    "Object",
    "Integer",
    "Long",
    "Double",
    "Float",
    "Boolean",
    "Character",
    "Byte",
    "Short",
    "List",
    "Map",
    "Set",
    "ArrayList",
    "HashMap",
    "HashSet",
    "Optional",
    "Stream",
    "Exception",
    "RuntimeException",
    "Throwable",
    "Class",
    "Thread",
];

const GO_KEYWORDS: &[&str] = &[
    "break",
    "default",
    "func",
    "interface",
    "select",
    "case",
    "defer",
    "go",
    "map",
    "struct",
    "chan",
    "else",
    "goto",
    "package",
    "switch",
    "const",
    "fallthrough",
    "if",
    "range",
    "type",
    "continue",
    "for",
    "import",
    "return",
    "var",
];

const GO_TYPES: &[&str] = &[
    "bool",
    "byte",
    "complex64",
    "complex128",
    "error",
    "float32",
    "float64",
    "int",
    "int8",
    "int16",
    "int32",
    "int64",
    "rune",
    "string",
    "uint",
    "uint8",
    "uint16",
    "uint32",
    "uint64",
    "uintptr",
    "any",
    "comparable",
];

const GO_CONSTANTS: &[&str] = &["true", "false", "nil", "iota"];

const GO_BUILTINS: &[&str] = &[
    "append", "cap", "clear", "close", "complex", "copy", "delete", "imag", "len", "make", "max",
    "min", "new", "panic", "print", "println", "real", "recover",
];

const CSHARP_KEYWORDS: &[&str] = &[
    "abstract",
    "as",
    "base",
    "break",
    "case",
    "catch",
    "checked",
    "class",
    "const",
    "continue",
    "default",
    "delegate",
    "do",
    "else",
    "enum",
    "event",
    "explicit",
    "extern",
    "finally",
    "fixed",
    "for",
    "foreach",
    "goto",
    "if",
    "implicit",
    "in",
    "interface",
    "internal",
    "is",
    "lock",
    "namespace",
    "new",
    "operator",
    "out",
    "override",
    "params",
    "private",
    "protected",
    "public",
    "readonly",
    "ref",
    "return",
    "sealed",
    "sizeof",
    "stackalloc",
    "static",
    "struct",
    "switch",
    "this",
    "throw",
    "try",
    "typeof",
    "unchecked",
    "unsafe",
    "using",
    "virtual",
    "volatile",
    "while",
    "async",
    "await",
    "yield",
    "var",
    "record",
    "init",
    "required",
    "file",
    "scoped",
    "global",
    "partial",
    "where",
    "get",
    "set",
    "add",
    "remove",
    "when",
    "nameof",
    "with",
];

const CSHARP_TYPES: &[&str] = &[
    "bool",
    "byte",
    "char",
    "decimal",
    "double",
    "dynamic",
    "float",
    "int",
    "long",
    "nint",
    "nuint",
    "object",
    "sbyte",
    "short",
    "string",
    "uint",
    "ulong",
    "ushort",
    "void",
    "Task",
    "List",
    "Dictionary",
    "IEnumerable",
    "Exception",
    "Console",
    "Guid",
    "DateTime",
    "TimeSpan",
    "Span",
    "ReadOnlySpan",
    "Nullable",
];

const JS_KEYWORDS: &[&str] = &[
    "async",
    "await",
    "break",
    "case",
    "catch",
    "class",
    "const",
    "continue",
    "debugger",
    "default",
    "delete",
    "do",
    "else",
    "export",
    "extends",
    "finally",
    "for",
    "from",
    "function",
    "get",
    "if",
    "import",
    "in",
    "instanceof",
    "let",
    "new",
    "of",
    "return",
    "set",
    "static",
    "super",
    "switch",
    "this",
    "throw",
    "try",
    "typeof",
    "var",
    "void",
    "while",
    "with",
    "yield",
    "as",
    "target",
    "meta",
    "using",
];

const TS_KEYWORDS: &[&str] = &[
    "abstract",
    "asserts",
    "constructor",
    "declare",
    "enum",
    "implements",
    "infer",
    "interface",
    "is",
    "keyof",
    "module",
    "namespace",
    "override",
    "readonly",
    "require",
    "satisfies",
    "type",
    "unique",
    "out",
    "accessor",
];

const JS_TYPES: &[&str] = &[
    "Array",
    "Boolean",
    "Date",
    "Error",
    "Function",
    "JSON",
    "Map",
    "Math",
    "Number",
    "Object",
    "Promise",
    "Proxy",
    "Reflect",
    "RegExp",
    "Set",
    "String",
    "Symbol",
    "WeakMap",
    "WeakSet",
    "bigint",
    "boolean",
    "number",
    "object",
    "string",
    "symbol",
    "undefined",
    "unknown",
    "never",
    "any",
    "void",
    "BigInt",
    "Record",
    "Partial",
    "Required",
    "Pick",
    "Omit",
    "Readonly",
    "ReturnType",
    "Parameters",
    "Awaited",
    "Uint8Array",
    "Int32Array",
    "ArrayBuffer",
    "HTMLElement",
    "Element",
];

const JS_CONSTANTS: &[&str] = &["true", "false", "null", "undefined", "NaN", "Infinity"];

const RUST_KEYWORDS: &[&str] = &[
    "as",
    "async",
    "await",
    "break",
    "const",
    "continue",
    "crate",
    "dyn",
    "else",
    "enum",
    "extern",
    "fn",
    "for",
    "if",
    "impl",
    "in",
    "let",
    "loop",
    "match",
    "mod",
    "move",
    "mut",
    "pub",
    "ref",
    "return",
    "self",
    "static",
    "struct",
    "super",
    "trait",
    "type",
    "unsafe",
    "use",
    "where",
    "while",
    "yield",
    "try",
    "macro_rules",
    "union",
    "raw",
    "safe",
];

const RUST_TYPES: &[&str] = &[
    "bool",
    "char",
    "str",
    "i8",
    "i16",
    "i32",
    "i64",
    "i128",
    "isize",
    "u8",
    "u16",
    "u32",
    "u64",
    "u128",
    "usize",
    "f32",
    "f64",
    "Self",
    "String",
    "Vec",
    "Option",
    "Result",
    "Box",
    "Rc",
    "Arc",
    "Cell",
    "RefCell",
    "HashMap",
    "HashSet",
    "BTreeMap",
    "BTreeSet",
    "VecDeque",
    "Path",
    "PathBuf",
    "OsStr",
    "OsString",
    "CString",
    "CStr",
    "Cow",
    "Pin",
    "Future",
    "Iterator",
    "IntoIterator",
    "Send",
    "Sync",
    "Sized",
    "Copy",
    "Clone",
    "Debug",
    "Default",
    "PartialEq",
    "Eq",
    "PartialOrd",
    "Ord",
    "Hash",
    "Display",
];

const RUST_CONSTANTS: &[&str] = &["true", "false", "None"];

const KOTLIN_KEYWORDS: &[&str] = &[
    "as",
    "break",
    "class",
    "continue",
    "do",
    "else",
    "for",
    "fun",
    "if",
    "in",
    "interface",
    "is",
    "object",
    "package",
    "return",
    "super",
    "this",
    "throw",
    "try",
    "typealias",
    "typeof",
    "val",
    "var",
    "when",
    "while",
    "by",
    "catch",
    "constructor",
    "finally",
    "import",
    "init",
    "where",
    "actual",
    "abstract",
    "annotation",
    "companion",
    "const",
    "crossinline",
    "data",
    "enum",
    "expect",
    "external",
    "final",
    "infix",
    "inline",
    "inner",
    "internal",
    "lateinit",
    "noinline",
    "open",
    "operator",
    "out",
    "override",
    "private",
    "protected",
    "public",
    "reified",
    "sealed",
    "suspend",
    "tailrec",
    "vararg",
];

const KOTLIN_TYPES: &[&str] = &[
    "Any",
    "Unit",
    "Nothing",
    "Boolean",
    "Byte",
    "Short",
    "Int",
    "Long",
    "Float",
    "Double",
    "Char",
    "String",
    "Array",
    "List",
    "MutableList",
    "Set",
    "MutableSet",
    "Map",
    "MutableMap",
    "Pair",
    "Triple",
    "Sequence",
    "Collection",
    "Iterable",
    "IntArray",
    "LongArray",
];

const SWIFT_KEYWORDS: &[&str] = &[
    "associatedtype",
    "class",
    "deinit",
    "enum",
    "extension",
    "fileprivate",
    "func",
    "import",
    "init",
    "inout",
    "internal",
    "let",
    "open",
    "operator",
    "private",
    "precedencegroup",
    "protocol",
    "public",
    "rethrows",
    "static",
    "struct",
    "subscript",
    "typealias",
    "var",
    "break",
    "case",
    "catch",
    "continue",
    "default",
    "defer",
    "do",
    "else",
    "fallthrough",
    "for",
    "guard",
    "if",
    "in",
    "repeat",
    "return",
    "throw",
    "switch",
    "where",
    "while",
    "as",
    "is",
    "self",
    "Self",
    "super",
    "throws",
    "try",
    "async",
    "await",
    "actor",
    "some",
    "any",
    "borrowing",
    "consuming",
    "convenience",
    "dynamic",
    "final",
    "get",
    "indirect",
    "infix",
    "lazy",
    "left",
    "mutating",
    "none",
    "nonmutating",
    "optional",
    "override",
    "postfix",
    "prefix",
    "required",
    "right",
    "set",
    "unowned",
    "weak",
    "willSet",
    "didSet",
    "package",
    "macro",
];

const SWIFT_TYPES: &[&str] = &[
    "Int",
    "Int8",
    "Int16",
    "Int32",
    "Int64",
    "UInt",
    "UInt8",
    "UInt16",
    "UInt32",
    "UInt64",
    "Float",
    "Double",
    "Bool",
    "String",
    "Character",
    "Void",
    "Array",
    "Dictionary",
    "Set",
    "Optional",
    "Result",
    "Error",
    "URL",
    "Data",
    "Date",
];

const SWIFT_CONSTANTS: &[&str] = &["true", "false", "nil"];

struct Clike {
    keywords: &'static [&'static str],
    extra_keywords: &'static [&'static str],
    types: &'static [&'static str],
    constants: &'static [&'static str],
    builtins: &'static [&'static str],
    nested_comments: bool,
    single_strings: bool,
    backticks: bool,
    backtick_escapes: bool,
    c_preprocessor: bool,
    at_macros: bool,
    triple_strings: bool,
    rust: bool,
}

fn clike_config(language: Language) -> Clike {
    let mut config = Clike {
        keywords: &[],
        extra_keywords: &[],
        types: &[],
        constants: &["true", "false", "null"],
        builtins: &[],
        nested_comments: false,
        single_strings: false,
        backticks: false,
        backtick_escapes: true,
        c_preprocessor: false,
        at_macros: false,
        triple_strings: false,
        rust: false,
    };
    match language {
        Language::C => {
            config.keywords = C_KEYWORDS;
            config.types = C_TYPES;
            config.constants = C_CONSTANTS;
            config.c_preprocessor = true;
        }
        Language::Cpp => {
            config.keywords = CPP_KEYWORDS;
            config.extra_keywords = C_KEYWORDS;
            config.types = CPP_TYPES;
            config.constants = CPP_CONSTANTS;
            config.c_preprocessor = true;
        }
        Language::Rust => {
            config.keywords = RUST_KEYWORDS;
            config.types = RUST_TYPES;
            config.constants = RUST_CONSTANTS;
            config.nested_comments = true;
            config.rust = true;
        }
        Language::Java => {
            config.keywords = JAVA_KEYWORDS;
            config.types = JAVA_TYPES;
            config.at_macros = true;
            config.triple_strings = true;
        }
        Language::Go => {
            config.keywords = GO_KEYWORDS;
            config.types = GO_TYPES;
            config.constants = GO_CONSTANTS;
            config.builtins = GO_BUILTINS;
            config.backticks = true;
            config.backtick_escapes = false;
        }
        Language::JavaScript => {
            config.keywords = JS_KEYWORDS;
            config.types = JS_TYPES;
            config.constants = JS_CONSTANTS;
            config.single_strings = true;
            config.backticks = true;
            config.at_macros = true;
        }
        Language::TypeScript => {
            config.keywords = TS_KEYWORDS;
            config.extra_keywords = JS_KEYWORDS;
            config.types = JS_TYPES;
            config.constants = JS_CONSTANTS;
            config.single_strings = true;
            config.backticks = true;
            config.at_macros = true;
        }
        Language::CSharp => {
            config.keywords = CSHARP_KEYWORDS;
            config.types = CSHARP_TYPES;
            config.c_preprocessor = true;
            config.triple_strings = true;
        }
        Language::Kotlin => {
            config.keywords = KOTLIN_KEYWORDS;
            config.types = KOTLIN_TYPES;
            config.at_macros = true;
            config.triple_strings = true;
        }
        Language::Swift => {
            config.keywords = SWIFT_KEYWORDS;
            config.types = SWIFT_TYPES;
            config.constants = SWIFT_CONSTANTS;
            config.at_macros = true;
            config.triple_strings = true;
        }
        _ => {}
    }
    config
}

fn is_type_intro(word: &str) -> bool {
    matches!(
        word,
        "class"
            | "struct"
            | "enum"
            | "interface"
            | "trait"
            | "record"
            | "union"
            | "impl"
            | "protocol"
            | "extension"
            | "type"
            | "typedef"
            | "object"
            | "actor"
    )
}

fn lex_clike(lx: &mut Lexer, language: Language) {
    let config = clike_config(language);
    let mut expect_type = false;
    while !lx.at_end() {
        let Some(b) = lx.peek() else { break };
        if b.is_ascii_whitespace() {
            lx.pos += 1;
            continue;
        }
        if expect_type && !is_word_start(b) {
            expect_type = false;
        }
        if b == b'/' && lx.starts_with("//") {
            let start = lx.pos;
            lx.pos += 2;
            lx.line_comment(start, TokenKind::Comment);
            continue;
        }
        if b == b'/' && lx.starts_with("/*") {
            let start = lx.pos;
            lx.block_comment(start, config.nested_comments, TokenKind::Comment);
            continue;
        }
        if config.rust
            && b == b'#'
            && (lx.peek_at(1) == Some(b'[')
                || (lx.peek_at(1) == Some(b'!') && lx.peek_at(2) == Some(b'[')))
        {
            let start = lx.pos;
            lx.pos += 1;
            if lx.peek() == Some(b'!') {
                lx.pos += 1;
            }
            lx.pos += 1;
            lx.skip_spaces();
            if lx.peek().is_some_and(is_word_start) {
                lx.scan_word();
            }
            lx.push(start, lx.pos, TokenKind::Macro);
            continue;
        }
        if config.c_preprocessor && b == b'#' && lx.at_line_start() {
            let start = lx.pos;
            lx.pos += 1;
            lx.skip_spaces();
            if lx.peek().is_some_and(is_word_start) {
                let (word_start, word_end) = lx.scan_word();
                let directive = &lx.text[word_start..word_end];
                lx.push(start, word_end, TokenKind::Macro);
                if matches!(language, Language::C | Language::Cpp)
                    && matches!(directive, "include" | "include_next" | "import")
                {
                    lx.skip_spaces();
                    if lx.peek() == Some(b'<') {
                        let header_start = lx.pos;
                        while let Some(byte) = lx.peek() {
                            if matches!(byte, b'>' | b'\n' | b'\r') {
                                break;
                            }
                            lx.pos += 1;
                        }
                        if lx.peek() == Some(b'>') {
                            lx.pos += 1;
                        }
                        lx.push(header_start, lx.pos, TokenKind::String);
                    }
                }
            }
            continue;
        }
        if config.at_macros && b == b'@' && lx.peek_at(1).is_some_and(is_word_start) {
            let start = lx.pos;
            lx.pos += 1;
            lx.scan_word();
            while lx.peek() == Some(b'.') && lx.peek_at(1).is_some_and(is_word_start) {
                lx.pos += 1;
                lx.scan_word();
            }
            lx.push(start, lx.pos, TokenKind::Macro);
            continue;
        }
        if config.rust && matches!(b, b'r' | b'b' | b'c') && try_rust_prefixed_string(lx) {
            continue;
        }
        if b == b'"' {
            let start = lx.pos;
            if config.triple_strings && lx.starts_with("\"\"\"") {
                scan_triple_string(lx, start, b'"', true);
            } else {
                lx.string(start, b'"', true, false, false, TokenKind::String);
            }
            continue;
        }
        if b == b'\'' {
            if config.single_strings {
                let start = lx.pos;
                lx.string(start, b'\'', true, false, false, TokenKind::String);
            } else if config.rust {
                lex_rust_quote(lx);
            } else {
                lex_char_literal(lx);
            }
            continue;
        }
        if b == b'`' && config.backticks {
            let start = lx.pos;
            lx.string(
                start,
                b'`',
                config.backtick_escapes,
                false,
                true,
                TokenKind::String,
            );
            continue;
        }
        if b.is_ascii_digit() {
            let start = lx.pos;
            lx.scan_number(start, true, true, true);
            continue;
        }
        if is_word_start(b) {
            let (start, end) = lx.scan_word();
            let word = &lx.text[start..end];
            if config.rust && lx.peek() == Some(b'!') && lx.peek_at(1) != Some(b'=') {
                lx.pos += 1;
                lx.push(start, lx.pos, TokenKind::Macro);
                continue;
            }
            if config.constants.contains(&word) {
                lx.push(start, end, TokenKind::Constant);
            } else if config.types.contains(&word) {
                lx.push(start, end, TokenKind::Type);
            } else if config.keywords.contains(&word) || config.extra_keywords.contains(&word) {
                lx.push(start, end, TokenKind::Keyword);
                if is_type_intro(word) {
                    expect_type = true;
                }
            } else if expect_type {
                lx.push(start, end, TokenKind::Type);
                expect_type = false;
            } else if config.builtins.contains(&word)
                || lx.next_non_space_byte_at(end) == Some(b'(')
            {
                lx.push(start, end, TokenKind::Function);
            }
            continue;
        }
        lx.pos += 1;
    }
}

fn scan_triple_string(lx: &mut Lexer, start: usize, quote: u8, escapes: bool) {
    lx.pos += 3;
    while !lx.at_end() {
        if escapes && lx.peek() == Some(b'\\') {
            lx.pos += 1;
            if !lx.at_end() {
                lx.pos += 1;
            }
            continue;
        }
        if lx.peek() == Some(quote) && lx.peek_at(1) == Some(quote) && lx.peek_at(2) == Some(quote)
        {
            lx.pos += 3;
            break;
        }
        lx.pos += 1;
    }
    lx.push(start, lx.pos, TokenKind::String);
}

fn lex_char_literal(lx: &mut Lexer) {
    let start = lx.pos;
    let bytes = lx.bytes;
    let mut at = start + 1;
    let mut closed = false;
    while let Some(&byte) = bytes.get(at) {
        if matches!(byte, b'\n' | b'\r') {
            break;
        }
        if byte == b'\\' {
            at += 2;
            if at - start > 24 {
                break;
            }
            continue;
        }
        if byte == b'\'' {
            at += 1;
            closed = true;
            break;
        }
        at += 1;
        if at - start > 24 {
            break;
        }
    }
    if closed {
        lx.pos = at;
        lx.push(start, at, TokenKind::String);
    } else {
        lx.pos = start + 1;
    }
}

fn lex_rust_quote(lx: &mut Lexer) {
    let start = lx.pos;
    let bytes = lx.bytes;
    let Some(&first) = bytes.get(start + 1) else {
        lx.pos += 1;
        return;
    };
    if first == b'\\' {
        lx.string(start, b'\'', true, false, false, TokenKind::String);
        return;
    }
    if let Some(ch) = lx.text[start + 1..].chars().next() {
        let end = start + 1 + ch.len_utf8();
        if bytes.get(end) == Some(&b'\'') {
            lx.pos = end + 1;
            lx.push(start, lx.pos, TokenKind::String);
            return;
        }
    }
    if is_word_start(first) {
        lx.pos = start + 1;
        let (_, end) = lx.scan_word();
        lx.push(start, end, TokenKind::Type);
        return;
    }
    lx.pos += 1;
}

fn try_rust_prefixed_string(lx: &mut Lexer) -> bool {
    let start = lx.pos;
    let bytes = lx.bytes;
    let mut at = start;
    let prefixed = matches!(bytes.get(at), Some(b'b' | b'c'));
    if prefixed {
        at += 1;
    }
    if bytes.get(at) == Some(&b'r') {
        at += 1;
        let hashes_start = at;
        while bytes.get(at) == Some(&b'#') {
            at += 1;
        }
        let hashes = at - hashes_start;
        if bytes.get(at) == Some(&b'"') {
            at += 1;
            loop {
                match bytes.get(at) {
                    None => {
                        at = bytes.len();
                        break;
                    }
                    Some(&b'"') => {
                        let mut end = at + 1;
                        let mut matched = 0;
                        while matched < hashes && bytes.get(end) == Some(&b'#') {
                            end += 1;
                            matched += 1;
                        }
                        if matched == hashes {
                            at = end;
                            break;
                        }
                        at += 1;
                    }
                    Some(_) => at += 1,
                }
            }
            lx.pos = at;
            lx.push(start, at, TokenKind::String);
            return true;
        }
        return false;
    }
    if prefixed && bytes.get(at) == Some(&b'"') {
        lx.pos = at;
        lx.string(start, b'"', true, false, false, TokenKind::String);
        return true;
    }
    false
}

/// 遍历扣除了搜索匹配区间后的可见 token；`excluded` 需按起点排序、互不重叠。
pub fn for_each_visible_token(
    tokens: &[Token],
    excluded: &[Range<usize>],
    mut visit: impl FnMut(Range<usize>, TokenKind),
) {
    let mut first_excluded = 0usize;
    for token in tokens {
        while first_excluded < excluded.len() && excluded[first_excluded].end <= token.range.start {
            first_excluded += 1;
        }
        let mut cursor = token.range.start;
        for cut in &excluded[first_excluded..] {
            if cut.start >= token.range.end {
                break;
            }
            if cut.end <= cursor {
                continue;
            }
            if cut.start > cursor {
                visit(cursor..cut.start.min(token.range.end), token.kind);
            }
            cursor = cut.end.max(cursor);
            if cursor >= token.range.end {
                break;
            }
        }
        if cursor < token.range.end {
            visit(cursor..token.range.end, token.kind);
        }
    }
}

/// 返回扣除了搜索匹配区间后的可见 token 列表。
pub fn visible_tokens(tokens: &[Token], excluded: &[Range<usize>]) -> Vec<Token> {
    let mut out: Vec<Token> = Vec::new();
    for_each_visible_token(tokens, excluded, |range, kind| {
        if let Some(last) = out.last_mut()
            && last.kind == kind
            && last.range.end == range.start
        {
            last.range.end = range.end;
            return;
        }
        out.push(Token { range, kind });
    });
    out
}

const PYTHON_KEYWORDS: &[&str] = &[
    "and", "as", "assert", "async", "await", "break", "case", "class", "continue", "def", "del",
    "elif", "else", "except", "finally", "for", "from", "global", "if", "import", "in", "is",
    "lambda", "match", "nonlocal", "not", "or", "pass", "raise", "return", "try", "type", "while",
    "with", "yield",
];

const PYTHON_TYPES: &[&str] = &[
    "bool",
    "bytearray",
    "bytes",
    "complex",
    "dict",
    "float",
    "frozenset",
    "int",
    "list",
    "object",
    "range",
    "set",
    "str",
    "tuple",
    "type",
    "BaseException",
    "Exception",
    "RuntimeError",
    "ValueError",
    "TypeError",
    "KeyError",
    "IndexError",
    "OSError",
    "IOError",
    "Path",
    "PathLike",
    "Any",
    "Optional",
    "Union",
    "List",
    "Dict",
    "Set",
    "Tuple",
    "Iterable",
    "Iterator",
    "Sequence",
    "Mapping",
    "Callable",
    "Self",
    "Literal",
    "Final",
    "ClassVar",
];

const PYTHON_CONSTANTS: &[&str] = &[
    "True",
    "False",
    "None",
    "NotImplemented",
    "Ellipsis",
    "__name__",
    "__main__",
    "__file__",
    "__package__",
];

const PYTHON_BUILTINS: &[&str] = &[
    "abs",
    "aiter",
    "all",
    "anext",
    "any",
    "ascii",
    "bin",
    "breakpoint",
    "callable",
    "chr",
    "classmethod",
    "compile",
    "delattr",
    "dir",
    "divmod",
    "enumerate",
    "eval",
    "exec",
    "filter",
    "format",
    "getattr",
    "globals",
    "hasattr",
    "hash",
    "help",
    "hex",
    "id",
    "input",
    "isinstance",
    "issubclass",
    "iter",
    "len",
    "locals",
    "map",
    "max",
    "memoryview",
    "min",
    "next",
    "oct",
    "open",
    "ord",
    "pow",
    "print",
    "property",
    "repr",
    "reversed",
    "round",
    "setattr",
    "slice",
    "sorted",
    "staticmethod",
    "sum",
    "super",
    "vars",
    "zip",
];

fn python_string_prefix(bytes: &[u8], at: usize) -> Option<(usize, u8, bool, bool)> {
    let mut i = at;
    while i < bytes.len()
        && i - at < 2
        && matches!(
            bytes[i],
            b'r' | b'R' | b'b' | b'B' | b'u' | b'U' | b'f' | b'F'
        )
    {
        i += 1;
    }
    let quote = *bytes.get(i)?;
    if !matches!(quote, b'\'' | b'"') {
        return None;
    }
    let prefix_len = i - at;
    let raw = bytes[at..i].iter().any(|byte| matches!(byte, b'r' | b'R'));
    let triple = bytes.get(i + 1) == Some(&quote) && bytes.get(i + 2) == Some(&quote);
    Some((prefix_len, quote, triple, raw))
}

fn lex_python(lx: &mut Lexer) {
    let mut expect_name: Option<TokenKind> = None;
    while !lx.at_end() {
        let Some(b) = lx.peek() else { break };
        if b.is_ascii_whitespace() {
            lx.pos += 1;
            continue;
        }
        if expect_name.is_some() && !is_word_start(b) {
            expect_name = None;
        }
        if b == b'#' {
            let start = lx.pos;
            lx.pos += 1;
            lx.line_comment(start, TokenKind::Comment);
            continue;
        }
        if let Some((prefix_len, quote, triple, raw)) = python_string_prefix(lx.bytes, lx.pos) {
            let start = lx.pos;
            lx.pos += prefix_len;
            if triple {
                scan_triple_string(lx, start, quote, !raw);
            } else {
                lx.string(start, quote, !raw, false, false, TokenKind::String);
            }
            continue;
        }
        if b == b'@' && lx.at_line_start() && lx.peek_at(1).is_some_and(is_word_start) {
            let start = lx.pos;
            lx.pos += 1;
            lx.scan_word();
            while lx.peek() == Some(b'.') && lx.peek_at(1).is_some_and(is_word_start) {
                lx.pos += 1;
                lx.scan_word();
            }
            lx.push(start, lx.pos, TokenKind::Macro);
            continue;
        }
        if b.is_ascii_digit() {
            let start = lx.pos;
            lx.scan_number(start, true, true, true);
            continue;
        }
        if is_word_start(b) {
            let (start, end) = lx.scan_word();
            let word = &lx.text[start..end];
            if let Some(kind) = expect_name.take() {
                lx.push(start, end, kind);
                continue;
            }
            if PYTHON_CONSTANTS.contains(&word) {
                lx.push(start, end, TokenKind::Constant);
            } else if PYTHON_KEYWORDS.contains(&word) {
                lx.push(start, end, TokenKind::Keyword);
                if word == "def" {
                    expect_name = Some(TokenKind::Function);
                } else if word == "class" {
                    expect_name = Some(TokenKind::Type);
                }
            } else if PYTHON_TYPES.contains(&word) {
                lx.push(start, end, TokenKind::Type);
            } else if PYTHON_BUILTINS.contains(&word)
                || lx.next_non_space_byte_at(end) == Some(b'(')
            {
                lx.push(start, end, TokenKind::Function);
            }
            continue;
        }
        lx.pos += 1;
    }
}

const SHELL_KEYWORDS: &[&str] = &[
    "if", "then", "else", "elif", "fi", "for", "while", "until", "do", "done", "case", "esac",
    "in", "function", "select", "time", "coproc", "return", "break", "continue", "exit",
];

const SHELL_BUILTINS: &[&str] = &[
    "alias",
    "bg",
    "bind",
    "builtin",
    "cd",
    "command",
    "declare",
    "dirs",
    "disown",
    "echo",
    "enable",
    "eval",
    "exec",
    "export",
    "false",
    "fc",
    "fg",
    "getopts",
    "hash",
    "help",
    "history",
    "jobs",
    "kill",
    "let",
    "local",
    "logout",
    "mapfile",
    "popd",
    "printf",
    "pushd",
    "pwd",
    "read",
    "readarray",
    "readonly",
    "set",
    "shift",
    "shopt",
    "source",
    "suspend",
    "test",
    "times",
    "trap",
    "true",
    "type",
    "typeset",
    "ulimit",
    "umask",
    "unalias",
    "unset",
    "wait",
];

fn shell_comment_start(lx: &Lexer) -> bool {
    match lx.pos.checked_sub(1).and_then(|at| lx.bytes.get(at)) {
        None => true,
        Some(byte) => {
            byte.is_ascii_whitespace() || matches!(byte, b';' | b'&' | b'|' | b'(' | b'{')
        }
    }
}

fn lex_shell(lx: &mut Lexer) {
    while !lx.at_end() {
        let Some(b) = lx.peek() else { break };
        if b.is_ascii_whitespace() {
            lx.pos += 1;
            continue;
        }
        if b == b'#' && shell_comment_start(lx) {
            let start = lx.pos;
            lx.pos += 1;
            lx.line_comment(start, TokenKind::Comment);
            continue;
        }
        if b == b'\'' {
            let start = lx.pos;
            lx.string(start, b'\'', false, false, true, TokenKind::String);
            continue;
        }
        if b == b'"' {
            let start = lx.pos;
            lx.string(start, b'"', true, false, true, TokenKind::String);
            continue;
        }
        if b == b'`' {
            let start = lx.pos;
            lx.string(start, b'`', true, false, true, TokenKind::String);
            continue;
        }
        if b == b'$' {
            let start = lx.pos;
            lx.pos += 1;
            match lx.peek() {
                Some(b'{') => {
                    lx.pos += 1;
                    while let Some(byte) = lx.peek() {
                        lx.pos += 1;
                        if byte == b'}' || byte == b'\n' {
                            break;
                        }
                    }
                    lx.push(start, lx.pos, TokenKind::Property);
                }
                Some(b'(') => {}
                Some(byte) if byte.is_ascii_alphanumeric() || byte == b'_' => {
                    while lx
                        .peek()
                        .is_some_and(|byte| byte.is_ascii_alphanumeric() || byte == b'_')
                    {
                        lx.pos += 1;
                    }
                    lx.push(start, lx.pos, TokenKind::Property);
                }
                Some(b'?' | b'#' | b'@' | b'*' | b'$' | b'!' | b'-') => {
                    lx.pos += 1;
                    lx.push(start, lx.pos, TokenKind::Property);
                }
                _ => {}
            }
            continue;
        }
        if b.is_ascii_digit() {
            let start = lx.pos;
            lx.scan_number(start, false, false, false);
            continue;
        }
        if is_word_start(b) {
            let (start, end) = lx.scan_word();
            let word = &lx.text[start..end];
            if matches!(word, "true" | "false") {
                lx.push(start, end, TokenKind::Constant);
            } else if SHELL_KEYWORDS.contains(&word) {
                lx.push(start, end, TokenKind::Keyword);
            } else if SHELL_BUILTINS.contains(&word) || lx.next_non_space_byte_at(end) == Some(b'(')
            {
                lx.push(start, end, TokenKind::Function);
            }
            continue;
        }
        lx.pos += 1;
    }
}

fn lex_json(lx: &mut Lexer) {
    while !lx.at_end() {
        let Some(b) = lx.peek() else { break };
        if b.is_ascii_whitespace() {
            lx.pos += 1;
            continue;
        }
        if b == b'/' && lx.starts_with("//") {
            let start = lx.pos;
            lx.pos += 2;
            lx.line_comment(start, TokenKind::Comment);
            continue;
        }
        if b == b'/' && lx.starts_with("/*") {
            let start = lx.pos;
            lx.block_comment(start, false, TokenKind::Comment);
            continue;
        }
        if b == b'"' {
            let start = lx.pos;
            let end = lx.scan_string(b'"', true, false, false);
            let kind = if lx.next_non_ws_byte_at(end) == Some(b':') {
                TokenKind::Property
            } else {
                TokenKind::String
            };
            lx.push(start, end, kind);
            continue;
        }
        if matches!(b, b'-' | b'0'..=b'9') {
            let start = lx.pos;
            if b == b'-' {
                let Some(next) = lx.peek_at(1) else {
                    lx.pos += 1;
                    continue;
                };
                if !next.is_ascii_digit() {
                    lx.pos += 1;
                    continue;
                }
                lx.pos += 1;
            }
            lx.scan_number(start, true, false, false);
            continue;
        }
        if is_word_start(b) {
            let (start, end) = lx.scan_word();
            let word = &lx.text[start..end];
            if matches!(word, "true" | "false" | "null") {
                lx.push(start, end, TokenKind::Constant);
            }
            continue;
        }
        lx.pos += 1;
    }
}

fn is_markup_name_start(byte: u8) -> bool {
    byte.is_ascii_alphabetic() || matches!(byte, b'_' | b':') || byte >= 0x80
}

fn is_markup_name_char(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b':' | b'-' | b'.') || byte >= 0x80
}

fn scan_until_token(lx: &mut Lexer, needle: &[u8]) {
    if lx.bytes[lx.pos..].starts_with(needle) {
        lx.pos += needle.len();
        return;
    }
    while !lx.at_end() {
        if lx.bytes[lx.pos..].starts_with(needle) {
            lx.pos += needle.len();
            break;
        }
        lx.pos += 1;
    }
}

fn lex_markup(lx: &mut Lexer) {
    while !lx.at_end() {
        let Some(b) = lx.peek() else { break };
        if lx.starts_with("<!--") {
            let start = lx.pos;
            lx.pos += 4;
            scan_until_token(lx, b"-->");
            lx.push(start, lx.pos, TokenKind::Comment);
            continue;
        }
        if lx.starts_with("<![CDATA[") {
            let start = lx.pos;
            lx.pos += 9;
            scan_until_token(lx, b"]]>");
            lx.push(start, lx.pos, TokenKind::String);
            continue;
        }
        if lx.starts_with("<!") || lx.starts_with("<?") {
            let start = lx.pos;
            lx.pos += 2;
            let mut quote = 0u8;
            while let Some(byte) = lx.peek() {
                lx.pos += 1;
                if quote != 0 {
                    if byte == quote {
                        quote = 0;
                    }
                } else if matches!(byte, b'\'' | b'"') {
                    quote = byte;
                } else if byte == b'>' {
                    break;
                }
            }
            lx.push(start, lx.pos, TokenKind::Macro);
            continue;
        }
        if b == b'<' {
            let next = lx.peek_at(1);
            if next == Some(b'/') || next.is_some_and(is_markup_name_start) {
                lx.pos += 1;
                if lx.peek() == Some(b'/') {
                    lx.pos += 1;
                }
                let name_start = lx.pos;
                while lx.peek().is_some_and(is_markup_name_char) {
                    lx.pos += 1;
                }
                let name_end = lx.pos;
                lx.push(name_start, name_end, TokenKind::Tag);
                while !lx.at_end() {
                    let Some(byte) = lx.peek() else { break };
                    if byte.is_ascii_whitespace() {
                        lx.pos += 1;
                        continue;
                    }
                    if lx.starts_with("/>") {
                        lx.pos += 2;
                        break;
                    }
                    if byte == b'>' {
                        lx.pos += 1;
                        break;
                    }
                    if byte == b'<' {
                        break;
                    }
                    if matches!(byte, b'\'' | b'"') {
                        let start = lx.pos;
                        lx.string(start, byte, false, false, true, TokenKind::String);
                        continue;
                    }
                    if is_markup_name_char(byte) {
                        let start = lx.pos;
                        while lx.peek().is_some_and(is_markup_name_char) {
                            lx.pos += 1;
                        }
                        lx.push(start, lx.pos, TokenKind::Property);
                        continue;
                    }
                    lx.pos += 1;
                }
                continue;
            }
        }
        if b == b'&' {
            let start = lx.pos;
            let mut at = lx.pos + 1;
            while at < lx.bytes.len()
                && at - start <= 16
                && (lx.bytes[at].is_ascii_alphanumeric() || lx.bytes[at] == b'#')
            {
                at += 1;
            }
            if lx.bytes.get(at) == Some(&b';') && at > start + 1 {
                lx.pos = at + 1;
                lx.push(start, lx.pos, TokenKind::Constant);
                continue;
            }
        }
        lx.pos += 1;
    }
}

fn is_css_ident_start(byte: u8) -> bool {
    byte.is_ascii_alphabetic() || matches!(byte, b'_' | b'-') || byte >= 0x80
}

fn is_css_ident_char(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-') || byte >= 0x80
}

fn css_comment_start(lx: &Lexer) -> bool {
    match lx.pos.checked_sub(1).and_then(|at| lx.bytes.get(at)) {
        None => true,
        Some(byte) => byte.is_ascii_whitespace() || matches!(byte, b';' | b'{' | b'}'),
    }
}

fn lex_css(lx: &mut Lexer) {
    while !lx.at_end() {
        let Some(b) = lx.peek() else { break };
        if b.is_ascii_whitespace() {
            lx.pos += 1;
            continue;
        }
        if b == b'/' && lx.starts_with("/*") {
            let start = lx.pos;
            lx.block_comment(start, false, TokenKind::Comment);
            continue;
        }
        if b == b'/' && lx.starts_with("//") && css_comment_start(lx) {
            let start = lx.pos;
            lx.pos += 2;
            lx.line_comment(start, TokenKind::Comment);
            continue;
        }
        if matches!(b, b'\'' | b'"') {
            let start = lx.pos;
            lx.string(start, b, true, false, false, TokenKind::String);
            continue;
        }
        if b == b'@' && lx.peek_at(1).is_some_and(is_css_ident_start) {
            let start = lx.pos;
            lx.pos += 1;
            while lx.peek().is_some_and(is_css_ident_char) {
                lx.pos += 1;
            }
            lx.push(start, lx.pos, TokenKind::Macro);
            continue;
        }
        if b == b'#' {
            let start = lx.pos;
            let mut at = lx.pos + 1;
            while lx
                .bytes
                .get(at)
                .is_some_and(|byte| is_css_ident_char(*byte))
            {
                at += 1;
            }
            if at > start + 1 {
                let hex_len = at - start - 1;
                let is_hex = lx.bytes[start + 1..at]
                    .iter()
                    .all(|byte| byte.is_ascii_hexdigit());
                lx.pos = at;
                let kind = if is_hex && matches!(hex_len, 3 | 4 | 6 | 8) {
                    TokenKind::Constant
                } else {
                    TokenKind::Property
                };
                lx.push(start, lx.pos, kind);
                continue;
            }
        }
        if b == b'.' && lx.peek_at(1).is_some_and(is_css_ident_start) {
            let start = lx.pos;
            lx.pos += 1;
            while lx.peek().is_some_and(is_css_ident_char) {
                lx.pos += 1;
            }
            lx.push(start, lx.pos, TokenKind::Tag);
            continue;
        }
        if b.is_ascii_digit()
            || (b == b'.' && lx.peek_at(1).is_some_and(|byte| byte.is_ascii_digit()))
        {
            let start = lx.pos;
            lx.scan_number(start, true, false, true);
            continue;
        }
        if b == b'-' && lx.peek_at(1).is_some_and(|byte| byte.is_ascii_digit()) {
            let start = lx.pos;
            lx.pos += 1;
            lx.scan_number(start, true, false, true);
            continue;
        }
        if is_css_ident_start(b) {
            let start = lx.pos;
            while lx.peek().is_some_and(is_css_ident_char) {
                lx.pos += 1;
            }
            let end = lx.pos;
            let word = &lx.text[start..end];
            let next = lx.next_non_ws_byte_at(end);
            let kind = if next == Some(b':') || word.starts_with("--") {
                Some(TokenKind::Property)
            } else if next == Some(b'(') {
                Some(TokenKind::Function)
            } else if matches!(
                word.to_ascii_lowercase().as_str(),
                "inherit"
                    | "initial"
                    | "unset"
                    | "revert"
                    | "auto"
                    | "none"
                    | "important"
                    | "transparent"
                    | "currentcolor"
            ) {
                Some(TokenKind::Constant)
            } else if word.starts_with('-') {
                Some(TokenKind::Property)
            } else {
                None
            };
            if let Some(kind) = kind {
                lx.push(start, end, kind);
            }
            continue;
        }
        lx.pos += 1;
    }
}

const SQL_KEYWORDS: &[&str] = &[
    "add",
    "all",
    "alter",
    "analyze",
    "and",
    "any",
    "as",
    "asc",
    "begin",
    "between",
    "by",
    "cascade",
    "case",
    "check",
    "collate",
    "column",
    "commit",
    "constraint",
    "create",
    "cross",
    "database",
    "default",
    "delete",
    "desc",
    "distinct",
    "drop",
    "else",
    "end",
    "except",
    "exists",
    "explain",
    "fetch",
    "first",
    "for",
    "foreign",
    "from",
    "full",
    "grant",
    "group",
    "having",
    "if",
    "in",
    "index",
    "inner",
    "insert",
    "intersect",
    "into",
    "is",
    "join",
    "key",
    "left",
    "like",
    "limit",
    "natural",
    "not",
    "offset",
    "on",
    "only",
    "or",
    "order",
    "outer",
    "over",
    "partition",
    "primary",
    "references",
    "rename",
    "replace",
    "returning",
    "revoke",
    "right",
    "rollback",
    "row",
    "rows",
    "schema",
    "select",
    "set",
    "table",
    "temporary",
    "then",
    "to",
    "transaction",
    "trigger",
    "truncate",
    "union",
    "unique",
    "update",
    "using",
    "values",
    "view",
    "when",
    "where",
    "window",
    "with",
];

const SQL_TYPES: &[&str] = &[
    "bigint",
    "bigserial",
    "binary",
    "bit",
    "blob",
    "bool",
    "boolean",
    "bytea",
    "char",
    "character",
    "clob",
    "date",
    "datetime",
    "decimal",
    "double",
    "enum",
    "float",
    "int",
    "int2",
    "int4",
    "int8",
    "integer",
    "interval",
    "json",
    "jsonb",
    "money",
    "numeric",
    "real",
    "serial",
    "smallint",
    "smallserial",
    "text",
    "time",
    "timestamp",
    "timestamptz",
    "tinyint",
    "uuid",
    "varbinary",
    "varchar",
    "xml",
    "year",
];

const SQL_CONSTANTS: &[&str] = &[
    "true",
    "false",
    "null",
    "unknown",
    "current_date",
    "current_time",
    "current_timestamp",
];

fn lex_sql(lx: &mut Lexer) {
    while !lx.at_end() {
        let Some(b) = lx.peek() else { break };
        if b.is_ascii_whitespace() {
            lx.pos += 1;
            continue;
        }
        if b == b'-' && lx.starts_with("--") {
            let start = lx.pos;
            lx.pos += 2;
            lx.line_comment(start, TokenKind::Comment);
            continue;
        }
        if b == b'/' && lx.starts_with("/*") {
            let start = lx.pos;
            lx.block_comment(start, false, TokenKind::Comment);
            continue;
        }
        if b == b'\'' {
            let start = lx.pos;
            lx.string(start, b'\'', true, true, true, TokenKind::String);
            continue;
        }
        if matches!(b, b'"' | b'`') {
            let start = lx.pos;
            lx.string(start, b, false, true, false, TokenKind::Property);
            continue;
        }
        if b == b'[' {
            let start = lx.pos;
            let mut at = lx.pos + 1;
            while at < lx.bytes.len() && lx.bytes[at] != b']' && lx.bytes[at] != b'\n' {
                at += 1;
            }
            if lx.bytes.get(at) == Some(&b']') {
                lx.pos = at + 1;
                lx.push(start, lx.pos, TokenKind::Property);
                continue;
            }
        }
        if b == b'@' && lx.peek_at(1).is_some_and(is_word_start) {
            let start = lx.pos;
            lx.pos += 1;
            lx.scan_word();
            lx.push(start, lx.pos, TokenKind::Property);
            continue;
        }
        if b.is_ascii_digit() {
            let start = lx.pos;
            lx.scan_number(start, true, false, true);
            continue;
        }
        if is_word_start(b) {
            let (start, end) = lx.scan_word();
            let word = &lx.text[start..end];
            if word_in_ci(SQL_CONSTANTS, word) {
                lx.push(start, end, TokenKind::Constant);
            } else if word_in_ci(SQL_TYPES, word) {
                lx.push(start, end, TokenKind::Type);
            } else if word_in_ci(SQL_KEYWORDS, word) {
                lx.push(start, end, TokenKind::Keyword);
            } else if lx.next_non_ws_byte_at(end) == Some(b'(') {
                lx.push(start, end, TokenKind::Function);
            }
            continue;
        }
        lx.pos += 1;
    }
}

fn find_yaml_comment(bytes: &[u8], start: usize, end: usize) -> Option<usize> {
    let mut quote = 0u8;
    let mut at = start;
    while at < end {
        let byte = bytes[at];
        if quote != 0 {
            if byte == b'\\' && quote == b'"' {
                at += 2;
                continue;
            }
            if byte == quote {
                quote = 0;
            }
            at += 1;
            continue;
        }
        if matches!(byte, b'\'' | b'"') {
            quote = byte;
            at += 1;
            continue;
        }
        if byte == b'#' && (at == start || bytes[at - 1].is_ascii_whitespace()) {
            return Some(at);
        }
        at += 1;
    }
    None
}

fn find_yaml_colon(bytes: &[u8], start: usize, end: usize) -> Option<usize> {
    let mut quote = 0u8;
    let mut depth = 0usize;
    let mut at = start;
    while at < end {
        let byte = bytes[at];
        if quote != 0 {
            if byte == b'\\' && quote == b'"' {
                at += 2;
                continue;
            }
            if byte == quote {
                quote = 0;
            }
            at += 1;
            continue;
        }
        match byte {
            b'\'' | b'"' => quote = byte,
            b'[' | b'{' => depth += 1,
            b']' | b'}' => depth = depth.saturating_sub(1),
            b':' if depth == 0 => {
                let following = bytes.get(at + 1).copied();
                if following.is_none_or(|byte| byte.is_ascii_whitespace() || byte == b'#') {
                    return Some(at);
                }
            }
            _ => {}
        }
        at += 1;
    }
    None
}

fn lex_yaml_scalar(lx: &mut Lexer, start: usize, end: usize) {
    let mut at = start;
    while at < end {
        let Some(&byte) = lx.bytes.get(at) else { break };
        if byte.is_ascii_whitespace() || matches!(byte, b',' | b'[' | b']' | b'{' | b'}' | b'-') {
            at += 1;
            continue;
        }
        if matches!(byte, b'\'' | b'"') {
            let token_start = at;
            at += 1;
            while at < end {
                let current = lx.bytes[at];
                if current == byte {
                    if byte == b'\'' && lx.bytes.get(at + 1) == Some(&b'\'') {
                        at += 2;
                        continue;
                    }
                    at += 1;
                    break;
                }
                if current == b'\\' && byte == b'"' {
                    at += 1;
                    if at < end {
                        at += 1;
                    }
                    continue;
                }
                at += 1;
            }
            lx.pos = at;
            lx.push(token_start, at, TokenKind::String);
            continue;
        }
        if matches!(byte, b'&' | b'*' | b'!') {
            let token_start = at;
            at += 1;
            while at < end && is_css_ident_char(lx.bytes[at]) {
                at += 1;
            }
            lx.pos = at;
            lx.push(token_start, at, TokenKind::Macro);
            continue;
        }
        if byte == b'~' {
            lx.pos = at + 1;
            lx.push(at, at + 1, TokenKind::Constant);
            at += 1;
            continue;
        }
        if byte.is_ascii_digit()
            || (matches!(byte, b'-' | b'+' | b'.')
                && lx.bytes.get(at + 1).is_some_and(u8::is_ascii_digit))
        {
            let token_start = at;
            lx.pos = at;
            if matches!(byte, b'-' | b'+' | b'.') {
                lx.pos += 1;
            }
            let digit_start = lx.pos;
            lx.scan_number(token_start, true, false, true);
            at = lx.pos.max(digit_start + 1).min(end);
            lx.pos = at;
            continue;
        }
        if is_word_start(byte) {
            let token_start = at;
            at += 1;
            while at < end && is_word_char(lx.bytes[at]) {
                at += 1;
            }
            let word = &lx.text[token_start..at];
            let lower = word.to_ascii_lowercase();
            if matches!(
                lower.as_str(),
                "true" | "false" | "null" | "yes" | "no" | "on" | "off"
            ) {
                lx.pos = at;
                lx.push(token_start, at, TokenKind::Constant);
            }
            continue;
        }
        at += 1;
    }
}

fn lex_yaml(lx: &mut Lexer) {
    let len = lx.bytes.len();
    let mut line_start = 0usize;
    while line_start < len {
        let mut line_end = line_start;
        while line_end < len && lx.bytes[line_end] != b'\n' {
            line_end += 1;
        }
        let mut content_end = line_end;
        if content_end > line_start && lx.bytes[content_end - 1] == b'\r' {
            content_end -= 1;
        }
        let comment_start = find_yaml_comment(lx.bytes, line_start, content_end);
        let code_end = comment_start.unwrap_or(content_end);
        let mut first = line_start;
        while first < code_end && matches!(lx.bytes[first], b' ' | b'\t') {
            first += 1;
        }
        let mut trimmed_end = code_end;
        while trimmed_end > first && lx.bytes[trimmed_end - 1].is_ascii_whitespace() {
            trimmed_end -= 1;
        }
        if first < trimmed_end {
            let line = &lx.text[first..trimmed_end];
            if matches!(line, "---" | "...") {
                lx.push(first, trimmed_end, TokenKind::Macro);
            } else {
                let mut key_start = first;
                loop {
                    let mut dash = key_start;
                    while dash < trimmed_end && lx.bytes[dash] == b'-' {
                        dash += 1;
                    }
                    if dash > key_start
                        && dash < trimmed_end
                        && lx.bytes[dash].is_ascii_whitespace()
                    {
                        key_start = dash;
                        while key_start < trimmed_end && lx.bytes[key_start].is_ascii_whitespace() {
                            key_start += 1;
                        }
                    } else {
                        break;
                    }
                }
                if let Some(colon) = find_yaml_colon(lx.bytes, key_start, trimmed_end) {
                    let mut key_end = colon;
                    while key_end > key_start && lx.bytes[key_end - 1].is_ascii_whitespace() {
                        key_end -= 1;
                    }
                    if key_end > key_start {
                        lx.push(key_start, key_end, TokenKind::Property);
                        lex_yaml_scalar(lx, colon + 1, trimmed_end);
                    } else {
                        lex_yaml_scalar(lx, key_start, trimmed_end);
                    }
                } else {
                    lex_yaml_scalar(lx, key_start, trimmed_end);
                }
            }
        }
        if let Some(comment_start) = comment_start {
            lx.push(comment_start, content_end, TokenKind::Comment);
        }
        if line_end >= len {
            break;
        }
        line_start = line_end + 1;
    }
}

fn toml_before_eq(lx: &Lexer, at: usize) -> bool {
    let line_start = lx.bytes[..at]
        .iter()
        .rposition(|&byte| byte == b'\n')
        .map_or(0, |index| index + 1);
    let line_end = lx.bytes[at..]
        .iter()
        .position(|&byte| byte == b'\n')
        .map_or(lx.bytes.len(), |offset| at + offset);
    let mut quote = 0u8;
    let mut index = line_start;
    while index < line_end {
        let byte = lx.bytes[index];
        if quote != 0 {
            if byte == b'\\' && quote == b'"' {
                index += 2;
                continue;
            }
            if byte == quote {
                quote = 0;
            }
            index += 1;
            continue;
        }
        if matches!(byte, b'\'' | b'"') {
            quote = byte;
        } else if byte == b'#' {
            return false;
        } else if byte == b'=' {
            return at < index;
        }
        index += 1;
    }
    false
}

fn scan_toml_atom(lx: &mut Lexer) -> usize {
    let start = lx.pos;
    let mut at = lx.pos;
    while let Some(&byte) = lx.bytes.get(at) {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'+' | b'-' | b'.' | b':') {
            at += 1;
        } else {
            break;
        }
    }
    lx.pos = at;
    start
}

fn lex_toml(lx: &mut Lexer) {
    while !lx.at_end() {
        let Some(byte) = lx.peek() else { break };
        if byte.is_ascii_whitespace() {
            lx.pos += 1;
            continue;
        }
        if byte == b'#' {
            let start = lx.pos;
            lx.pos += 1;
            lx.line_comment(start, TokenKind::Comment);
            continue;
        }
        if byte == b'[' && lx.at_line_start() {
            let start = lx.pos;
            let mut at = lx.pos;
            while at < lx.bytes.len() && !matches!(lx.bytes[at], b'\n' | b'\r') {
                at += 1;
                if lx.bytes[at - 1] == b']' {
                    if lx.bytes.get(at) == Some(&b']') {
                        at += 1;
                    }
                    break;
                }
            }
            lx.pos = at;
            lx.push(start, at, TokenKind::Property);
            continue;
        }
        if byte == b'"' || byte == b'\'' {
            let start = lx.pos;
            let triple =
                lx.bytes.get(start + 1) == Some(&byte) && lx.bytes.get(start + 2) == Some(&byte);
            let is_key = !triple && toml_before_eq(lx, start);
            if triple {
                scan_triple_string(lx, start, byte, byte == b'"');
            } else {
                let kind = if is_key {
                    TokenKind::Property
                } else {
                    TokenKind::String
                };
                lx.string(start, byte, byte == b'"', false, false, kind);
            }
            continue;
        }
        let is_key = toml_before_eq(lx, lx.pos);
        if byte.is_ascii_digit()
            || matches!(byte, b'+' | b'-')
                && lx
                    .peek_at(1)
                    .is_some_and(|next| next.is_ascii_digit() || next == b'.')
        {
            let start = scan_toml_atom(lx);
            lx.push(start, lx.pos, TokenKind::Number);
            continue;
        }
        if byte.is_ascii_alphabetic() || byte == b'_' {
            let start = lx.pos;
            let mut at = lx.pos;
            while at < lx.bytes.len()
                && (lx.bytes[at].is_ascii_alphanumeric()
                    || matches!(lx.bytes[at], b'_' | b'-' | b'.'))
            {
                at += 1;
            }
            if is_key {
                lx.pos = at;
                lx.push(start, at, TokenKind::Property);
            } else {
                let word = &lx.text[start..at];
                lx.pos = at;
                match word {
                    "true" | "false" | "inf" | "nan" => {
                        lx.push(start, at, TokenKind::Constant);
                    }
                    _ => {}
                }
            }
            continue;
        }
        lx.pos += 1;
    }
}

fn ini_find_separator(lx: &Lexer, start: usize, end: usize) -> Option<usize> {
    let mut quote = 0u8;
    let mut at = start;
    while at < end {
        let byte = lx.bytes[at];
        if quote != 0 {
            if byte == b'\\' && quote == b'"' {
                at += 2;
                continue;
            }
            if byte == quote {
                quote = 0;
            }
            at += 1;
            continue;
        }
        match byte {
            b'\'' | b'"' => quote = byte,
            b'=' | b':' => return Some(at),
            _ => {}
        }
        at += 1;
    }
    None
}

fn ini_find_comment(lx: &Lexer, start: usize, end: usize) -> Option<usize> {
    let mut quote = 0u8;
    let mut at = start;
    while at < end {
        let byte = lx.bytes[at];
        if quote != 0 {
            if byte == b'\\' && quote == b'"' {
                at += 2;
                continue;
            }
            if byte == quote {
                quote = 0;
            }
            at += 1;
            continue;
        }
        if matches!(byte, b'\'' | b'"') {
            quote = byte;
            at += 1;
            continue;
        }
        if matches!(byte, b';' | b'#' | b'!')
            && at > start
            && lx.bytes[at - 1].is_ascii_whitespace()
            && lx.bytes[start..at]
                .iter()
                .any(|byte| !byte.is_ascii_whitespace())
        {
            return Some(at);
        }
        at += 1;
    }
    None
}

fn lex_ini_value(lx: &mut Lexer, start: usize, end: usize) {
    let mut at = start;
    while at < end {
        let Some(&byte) = lx.bytes.get(at) else { break };
        if byte.is_ascii_whitespace() || matches!(byte, b',' | b';' | b'!') {
            at += 1;
            continue;
        }
        if matches!(byte, b'\'' | b'"') {
            let token_start = at;
            at += 1;
            while at < end {
                let current = lx.bytes[at];
                if current == byte {
                    at += 1;
                    break;
                }
                if current == b'\\' && byte == b'"' {
                    at += 1;
                    if at < end {
                        at += 1;
                    }
                    continue;
                }
                at += 1;
            }
            lx.push(token_start, at, TokenKind::String);
            continue;
        }
        if byte.is_ascii_digit()
            || (matches!(byte, b'+' | b'-' | b'.')
                && lx.bytes.get(at + 1).is_some_and(u8::is_ascii_digit))
        {
            let token_start = at;
            if matches!(byte, b'+' | b'-' | b'.') {
                at += 1;
            }
            while at < end && (lx.bytes[at].is_ascii_digit() || lx.bytes[at] == b'_') {
                at += 1;
            }
            if at < end
                && lx.bytes[at] == b'.'
                && lx.bytes.get(at + 1).is_some_and(u8::is_ascii_digit)
            {
                at += 1;
                while at < end && (lx.bytes[at].is_ascii_digit() || lx.bytes[at] == b'_') {
                    at += 1;
                }
            }
            lx.push(token_start, at, TokenKind::Number);
            continue;
        }
        if is_word_start(byte) {
            let token_start = at;
            at += 1;
            while at < end && is_word_char(lx.bytes[at]) {
                at += 1;
            }
            let word = &lx.text[token_start..at];
            if matches!(
                word.to_ascii_lowercase().as_str(),
                "true" | "false" | "yes" | "no" | "on" | "off" | "null" | "none"
            ) {
                lx.push(token_start, at, TokenKind::Constant);
            }
            continue;
        }
        at += 1;
    }
}

fn lex_ini(lx: &mut Lexer) {
    let len = lx.bytes.len();
    let mut line_start = 0usize;
    while line_start < len {
        let mut line_end = line_start;
        while line_end < len && lx.bytes[line_end] != b'\n' {
            line_end += 1;
        }
        let mut content_end = line_end;
        if content_end > line_start && lx.bytes[content_end - 1] == b'\r' {
            content_end -= 1;
        }
        let mut first = line_start;
        while first < content_end && matches!(lx.bytes[first], b' ' | b'\t') {
            first += 1;
        }
        if first < content_end {
            let byte = lx.bytes[first];
            if matches!(byte, b';' | b'#' | b'!') {
                lx.push(first, content_end, TokenKind::Comment);
            } else if byte == b'[' {
                let mut close = first + 1;
                while close < content_end && lx.bytes[close] != b']' {
                    close += 1;
                }
                let header_end = (close + 1).min(content_end);
                lx.push(first, header_end, TokenKind::Property);
                if let Some(comment) = ini_find_comment(lx, header_end, content_end) {
                    lx.push(comment, content_end, TokenKind::Comment);
                }
            } else if let Some(separator) = ini_find_separator(lx, first, content_end) {
                let mut key_end = separator;
                while key_end > first && lx.bytes[key_end - 1].is_ascii_whitespace() {
                    key_end -= 1;
                }
                if key_end > first {
                    lx.push(first, key_end, TokenKind::Property);
                }
                let value_start = separator + 1;
                let comment = ini_find_comment(lx, value_start, content_end);
                let value_end = comment.unwrap_or(content_end);
                lex_ini_value(lx, value_start, value_end);
                if let Some(comment) = comment {
                    lx.push(comment, content_end, TokenKind::Comment);
                }
            }
        }
        if line_end >= len {
            break;
        }
        line_start = line_end + 1;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kinds_for<'a>(text: &'a str, tokens: &'a [Token], kind: TokenKind) -> Vec<&'a str> {
        tokens
            .iter()
            .filter(|token| token.kind == kind)
            .map(|token| &text[token.range.clone()])
            .collect()
    }

    fn assert_token_invariants(text: &str, tokens: &[Token]) {
        let mut previous_end = 0;
        for token in tokens {
            assert!(
                token.range.start < token.range.end,
                "empty token in {:?}",
                token.range
            );
            assert!(
                previous_end <= token.range.start,
                "tokens overlap or are unsorted: {:?}",
                tokens
            );
            assert!(token.range.end <= text.len());
            assert!(
                text.is_char_boundary(token.range.start) && text.is_char_boundary(token.range.end),
                "token splits UTF-8: {:?}",
                token.range
            );
            previous_end = token.range.end;
        }
    }

    fn tokenize_language(language: Language, text: &str) -> Vec<Token> {
        let tokens = tokenize(Some(language), text);
        assert_token_invariants(text, &tokens);
        tokens
    }

    #[test]
    fn detects_languages_from_urls_shebang_and_unknowns() {
        assert_eq!(
            language_for_url("https://example.com/a/b/main.cpp", ""),
            Some(Language::Cpp)
        );
        assert_eq!(
            language_for_url(
                "https://example.com/a/%E4%B8%AD%E6%96%87/script.PY?rev=3",
                ""
            ),
            Some(Language::Python)
        );
        assert_eq!(
            language_for_url(
                "https://example.com/browser",
                "#!/usr/bin/env python3\nprint(1)"
            ),
            Some(Language::Python)
        );
        assert_eq!(
            language_for_url("https://example.com/browser", "#!/bin/bash\necho hi"),
            Some(Language::Shell)
        );
        assert_eq!(
            language_for_url("https://example.com/browser", "#!/usr/bin/node\nlet x = 1"),
            Some(Language::JavaScript)
        );
        assert_eq!(
            language_for_url("https://example.com/.bashrc", ""),
            Some(Language::Shell)
        );
        assert_eq!(
            language_for_url("https://example.com/README.md", "# title"),
            None
        );
        for (url, language) in [
            ("https://example.com/main.c", Language::C),
            ("https://example.com/main.cpp", Language::Cpp),
            ("https://example.com/app.py", Language::Python),
            ("https://example.com/main.rs", Language::Rust),
            ("https://example.com/Main.java", Language::Java),
            ("https://example.com/main.go", Language::Go),
            ("https://example.com/app.js", Language::JavaScript),
            ("https://example.com/app.ts", Language::TypeScript),
            ("https://example.com/App.cs", Language::CSharp),
            ("https://example.com/Main.kt", Language::Kotlin),
            ("https://example.com/App.swift", Language::Swift),
            ("https://example.com/deploy.sh", Language::Shell),
            ("https://example.com/data.json", Language::Json),
            ("https://example.com/config.xml", Language::Xml),
            ("https://example.com/index.html", Language::Html),
            ("https://example.com/site.css", Language::Css),
            ("https://example.com/query.sql", Language::Sql),
            ("https://example.com/ci.yml", Language::Yaml),
            ("https://example.com/Cargo.toml", Language::Toml),
            ("https://example.com/config.ini", Language::Ini),
            ("https://example.com/settings.CFG", Language::Ini),
            ("https://example.com/.editorconfig", Language::Ini),
        ] {
            assert_eq!(language_for_url(url, ""), Some(language), "{url}");
        }
    }

    #[test]
    fn tokenizes_cpp_keywords_types_functions_macros_and_literals() {
        let source = r#"#include <vector>
// comment
int add(int a, int b) {
    const auto value = a + b + 42;
    std::vector<int> items;
    return value > 0 ? value : NULL;
}
"#;
        let tokens = tokenize_language(Language::Cpp, source);
        assert_eq!(
            kinds_for(source, &tokens, TokenKind::Macro),
            vec!["#include"]
        );
        assert!(
            kinds_for(source, &tokens, TokenKind::String).contains(&"<vector>"),
            "{tokens:?}"
        );
        assert!(kinds_for(source, &tokens, TokenKind::Comment).contains(&"// comment"));
        assert_eq!(
            kinds_for(source, &tokens, TokenKind::Keyword),
            vec!["const", "auto", "return"]
        );
        assert!(kinds_for(source, &tokens, TokenKind::Type).contains(&"int"));
        assert!(kinds_for(source, &tokens, TokenKind::Type).contains(&"std"));
        assert!(kinds_for(source, &tokens, TokenKind::Function).contains(&"add"));
        assert!(kinds_for(source, &tokens, TokenKind::Number).contains(&"42"));
        assert!(kinds_for(source, &tokens, TokenKind::Constant).contains(&"NULL"));
    }

    #[test]
    fn tokenizes_python_with_decorators_triple_strings_and_unicode() {
        let source = r#"@cache
def greet(name: str) -> str:
    """返回问候语，包含中文字符"""
    # 注释
    message = f"你好, {name}!"
    return message if name else None
"#;
        let tokens = tokenize_language(Language::Python, source);
        assert!(kinds_for(source, &tokens, TokenKind::Macro).contains(&"@cache"));
        assert!(kinds_for(source, &tokens, TokenKind::Keyword).contains(&"def"));
        assert!(kinds_for(source, &tokens, TokenKind::Function).contains(&"greet"));
        assert!(kinds_for(source, &tokens, TokenKind::Type).contains(&"str"));
        assert!(
            kinds_for(source, &tokens, TokenKind::String)
                .iter()
                .any(|token| token.contains("返回问候语"))
        );
        assert!(
            kinds_for(source, &tokens, TokenKind::String)
                .iter()
                .any(|token| token.contains("你好"))
        );
        assert!(kinds_for(source, &tokens, TokenKind::Comment).contains(&"# 注释"));
        assert!(kinds_for(source, &tokens, TokenKind::Constant).contains(&"None"));
    }

    #[test]
    fn tokenizes_additional_languages_without_overlaps() {
        let rust = r###"#[derive(Debug)]
fn main() { let s = r#"hi"#; println!("{}", s); }"###;
        let rust_tokens = tokenize_language(Language::Rust, rust);
        assert!(kinds_for(rust, &rust_tokens, TokenKind::Macro).contains(&"#[derive"));
        assert!(kinds_for(rust, &rust_tokens, TokenKind::Macro).contains(&"println!"));
        assert!(kinds_for(rust, &rust_tokens, TokenKind::String).contains(&"r#\"hi\"#"));

        let shell = "#!/bin/sh\nname=\"中文\"\necho \"hi\" $name # done";
        let shell_tokens = tokenize_language(Language::Shell, shell);
        assert!(kinds_for(shell, &shell_tokens, TokenKind::Comment).contains(&"#!/bin/sh"));
        assert!(kinds_for(shell, &shell_tokens, TokenKind::Function).contains(&"echo"));
        assert!(kinds_for(shell, &shell_tokens, TokenKind::Property).contains(&"$name"));
        assert!(kinds_for(shell, &shell_tokens, TokenKind::Comment).contains(&"# done"));

        let json = r#"{"中文": [1, true, null]}"#;
        let json_tokens = tokenize_language(Language::Json, json);
        assert!(kinds_for(json, &json_tokens, TokenKind::Property).contains(&"\"中文\""));
        assert!(kinds_for(json, &json_tokens, TokenKind::Number).contains(&"1"));
        assert!(kinds_for(json, &json_tokens, TokenKind::Constant).contains(&"true"));

        let xml = r#"<!-- 注释 --><node key="值">text</node>"#;
        let xml_tokens = tokenize_language(Language::Xml, xml);
        assert!(kinds_for(xml, &xml_tokens, TokenKind::Comment).contains(&"<!-- 注释 -->"));
        assert!(kinds_for(xml, &xml_tokens, TokenKind::Tag).contains(&"node"));
        assert!(kinds_for(xml, &xml_tokens, TokenKind::Property).contains(&"key"));
        assert!(kinds_for(xml, &xml_tokens, TokenKind::String).contains(&"\"值\""));

        let css = ".box { color: #fff; --gap: 1rem; display: flex; @media (min-width: 8px) {} }";
        let css_tokens = tokenize_language(Language::Css, css);
        assert!(kinds_for(css, &css_tokens, TokenKind::Tag).contains(&".box"));
        assert!(kinds_for(css, &css_tokens, TokenKind::Property).contains(&"color"));
        assert!(kinds_for(css, &css_tokens, TokenKind::Constant).contains(&"#fff"));
        assert!(kinds_for(css, &css_tokens, TokenKind::Property).contains(&"--gap"));
        assert!(kinds_for(css, &css_tokens, TokenKind::Macro).contains(&"@media"));
        assert!(kinds_for(css, &css_tokens, TokenKind::Number).contains(&"8px"));

        let sql = "SELECT id FROM users WHERE name = 'x' AND id >= 10 -- 注释";
        let sql_tokens = tokenize_language(Language::Sql, sql);
        assert!(kinds_for(sql, &sql_tokens, TokenKind::Keyword).contains(&"SELECT"));
        assert!(kinds_for(sql, &sql_tokens, TokenKind::Keyword).contains(&"WHERE"));
        assert!(kinds_for(sql, &sql_tokens, TokenKind::String).contains(&"'x'"));
        assert!(kinds_for(sql, &sql_tokens, TokenKind::Comment).contains(&"-- 注释"));

        let yaml = "name: value # 注释\nitems:\n  - 12\n  - true\n";
        let yaml_tokens = tokenize_language(Language::Yaml, yaml);
        assert!(kinds_for(yaml, &yaml_tokens, TokenKind::Property).contains(&"name"));
        assert!(kinds_for(yaml, &yaml_tokens, TokenKind::Property).contains(&"items"));
        assert!(kinds_for(yaml, &yaml_tokens, TokenKind::Number).contains(&"12"));
        assert!(kinds_for(yaml, &yaml_tokens, TokenKind::Constant).contains(&"true"));
        assert!(kinds_for(yaml, &yaml_tokens, TokenKind::Comment).contains(&"# 注释"));

        let toml = "[package]\nname = \"svnwb\"\nversion = 1\n[features]\ndefault = true\n";
        let toml_tokens = tokenize_language(Language::Toml, toml);
        assert!(kinds_for(toml, &toml_tokens, TokenKind::Property).contains(&"[package]"));
        assert!(kinds_for(toml, &toml_tokens, TokenKind::Property).contains(&"name"));
        assert!(kinds_for(toml, &toml_tokens, TokenKind::String).contains(&"\"svnwb\""));
        assert!(kinds_for(toml, &toml_tokens, TokenKind::Number).contains(&"1"));
        assert!(kinds_for(toml, &toml_tokens, TokenKind::Constant).contains(&"true"));

        let ini = "[server]\nhost = \"localhost\" ; 注释\nport = 8080\nenabled = true\n; 全行注释\n[中文]\n路径 = \"/tmp/中文\"\n";
        let ini_tokens = tokenize_language(Language::Ini, ini);
        assert!(kinds_for(ini, &ini_tokens, TokenKind::Property).contains(&"[server]"));
        assert!(kinds_for(ini, &ini_tokens, TokenKind::Property).contains(&"host"));
        assert!(kinds_for(ini, &ini_tokens, TokenKind::Property).contains(&"路径"));
        assert!(kinds_for(ini, &ini_tokens, TokenKind::String).contains(&"\"localhost\""));
        assert!(kinds_for(ini, &ini_tokens, TokenKind::String).contains(&"\"/tmp/中文\""));
        assert!(kinds_for(ini, &ini_tokens, TokenKind::Number).contains(&"8080"));
        assert!(kinds_for(ini, &ini_tokens, TokenKind::Constant).contains(&"true"));
        assert!(kinds_for(ini, &ini_tokens, TokenKind::Comment).contains(&"; 注释"));
        assert!(kinds_for(ini, &ini_tokens, TokenKind::Comment).contains(&"; 全行注释"));

        let samples: &[(Language, &str, TokenKind, &str)] = &[
            (
                Language::C,
                "#include <stdio.h>\nint main(void) { return 0; }",
                TokenKind::Keyword,
                "return",
            ),
            (
                Language::Java,
                "public class Main { int value = 1; // 注释\n}",
                TokenKind::Keyword,
                "class",
            ),
            (
                Language::Go,
                "func add(a int) int { return a }",
                TokenKind::Keyword,
                "func",
            ),
            (
                Language::JavaScript,
                "const greet = () => `hi`; // 注释",
                TokenKind::String,
                "`hi`",
            ),
            (
                Language::TypeScript,
                "interface User { name: string; }",
                TokenKind::Type,
                "User",
            ),
            (
                Language::CSharp,
                "public class App { static void Main() {} }",
                TokenKind::Type,
                "App",
            ),
            (
                Language::Kotlin,
                "fun greet(name: String) = \"hi\"",
                TokenKind::Type,
                "String",
            ),
            (
                Language::Swift,
                "func greet(name: String) { return }",
                TokenKind::Keyword,
                "func",
            ),
            (
                Language::Html,
                "<div class=\"box\">文本</div><!-- 注释 -->",
                TokenKind::Property,
                "class",
            ),
        ];
        for &(language, source, kind, expected) in samples {
            let tokens = tokenize_language(language, source);
            assert!(
                kinds_for(source, &tokens, kind).contains(&expected),
                "{language:?} 缺少 {kind:?} {expected:?}: {tokens:?}"
            );
        }
    }

    #[test]
    fn tokenizer_is_utf8_safe_on_unterminated_and_truncated_input() {
        let samples = [
            Language::Cpp,
            Language::Python,
            Language::Rust,
            Language::Java,
            Language::Go,
            Language::JavaScript,
            Language::TypeScript,
            Language::CSharp,
            Language::Kotlin,
            Language::Swift,
            Language::Shell,
            Language::Json,
            Language::Xml,
            Language::Html,
            Language::Css,
            Language::Sql,
            Language::Yaml,
            Language::Toml,
            Language::Ini,
        ];
        for language in samples {
            for text in [
                "",
                "中文",
                "/* 未关闭",
                "\"未关闭\n\"",
                "r#\"未关闭",
                "key: \"未关闭\n# 注释",
                "name = \"\"\"未关闭",
                "'",
            ] {
                let tokens = tokenize_language(language, text);
                for token in tokens {
                    assert!(text.is_char_boundary(token.range.start));
                    assert!(text.is_char_boundary(token.range.end));
                }
            }
        }
        assert!(tokenize(None, "int x = 1;").is_empty());
    }

    #[test]
    fn subtracts_and_keeps_visible_tokens_outside_search_matches() {
        let source = "int value = 42; // value";
        let tokens = tokenize_language(Language::Cpp, source);
        let first = source.find("value").unwrap();
        let second = source.rfind("value").unwrap();
        let matches = [first..first + 5, second..second + 5];
        let visible = visible_tokens(&tokens, &matches);
        assert!(visible.iter().all(|token| {
            matches
                .iter()
                .all(|range| token.range.end <= range.start || token.range.start >= range.end)
        }));
        assert_eq!(
            subtract_ranges(0..source.len(), &matches),
            vec![0..matches[0].start, matches[0].end..matches[1].start]
        );
        let partial = first + 2..first + 4;
        assert_eq!(
            subtract_ranges(0..source.len(), std::slice::from_ref(&partial)),
            vec![0..first + 2, first + 4..source.len()]
        );
        let rebuilt: String = visible
            .iter()
            .map(|token| &source[token.range.clone()])
            .collect();
        assert!(!rebuilt.contains("value"));
        assert!(rebuilt.contains("42"));
        assert!(rebuilt.contains("int"));
    }
}
