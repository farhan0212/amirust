//! Lexer dengan posisi baris/kolom (1-based) untuk diagnostik.

use super::ast::{Tok, TokKind};
use super::err;
use crate::StrategyError;

pub fn lex(src: &str) -> Result<Vec<Tok>, StrategyError> {
    let chars: Vec<char> = src.chars().collect();
    let mut i = 0usize;
    let mut line = 1usize;
    let mut col = 1usize;
    let mut out = Vec::new();
    let n = chars.len();

    let advance = |i: &mut usize, line: &mut usize, col: &mut usize| {
        if *i < n {
            if chars[*i] == '\n' {
                *line += 1;
                *col = 1;
            } else {
                *col += 1;
            }
            *i += 1;
        }
    };

    while i < n {
        let c = chars[i];
        if c.is_whitespace() {
            advance(&mut i, &mut line, &mut col);
            continue;
        }
        // komentar // atau #
        if c == '#' || (c == '/' && i + 1 < n && chars[i + 1] == '/') {
            while i < n && chars[i] != '\n' {
                advance(&mut i, &mut line, &mut col);
            }
            continue;
        }
        // komentar blok /* ... */
        if c == '/' && i + 1 < n && chars[i + 1] == '*' {
            let (sl, sc) = (line, col);
            advance(&mut i, &mut line, &mut col);
            advance(&mut i, &mut line, &mut col);
            let mut closed = false;
            while i < n {
                if chars[i] == '*' && i + 1 < n && chars[i + 1] == '/' {
                    advance(&mut i, &mut line, &mut col);
                    advance(&mut i, &mut line, &mut col);
                    closed = true;
                    break;
                }
                advance(&mut i, &mut line, &mut col);
            }
            if !closed {
                return Err(err(sl, sc, "komentar /* tidak ditutup"));
            }
            continue;
        }
        // angka (termasuk desimal dan eksponen)
        if c.is_ascii_digit() || (c == '.' && i + 1 < n && chars[i + 1].is_ascii_digit()) {
            let (sl, sc) = (line, col);
            let start = i;
            let mut seen_dot = false;
            while i < n {
                let ch = chars[i];
                if ch.is_ascii_digit() {
                    advance(&mut i, &mut line, &mut col);
                } else if ch == '.' && !seen_dot {
                    seen_dot = true;
                    advance(&mut i, &mut line, &mut col);
                } else {
                    break;
                }
            }
            if i < n && (chars[i] == 'e' || chars[i] == 'E') {
                let save_i = i;
                let mut j = i + 1;
                if j < n && (chars[j] == '+' || chars[j] == '-') {
                    j += 1;
                }
                if j < n && chars[j].is_ascii_digit() {
                    while i < j {
                        advance(&mut i, &mut line, &mut col);
                    }
                    while i < n && chars[i].is_ascii_digit() {
                        advance(&mut i, &mut line, &mut col);
                    }
                } else {
                    let _ = save_i;
                }
            }
            let s: String = chars[start..i].iter().collect();
            let v: f64 = s
                .parse()
                .map_err(|_| err(sl, sc, format!("angka tidak valid: {s}")))?;
            out.push(Tok {
                kind: TokKind::Num(v),
                line: sl,
                col: sc,
            });
            continue;
        }
        if c == '"' {
            let (sl, sc) = (line, col);
            advance(&mut i, &mut line, &mut col);
            let mut s = String::new();
            let mut closed = false;
            while i < n {
                let ch = chars[i];
                if ch == '\\' && i + 1 < n {
                    let nx = chars[i + 1];
                    s.push(match nx {
                        'n' => '\n',
                        't' => '\t',
                        other => other,
                    });
                    advance(&mut i, &mut line, &mut col);
                    advance(&mut i, &mut line, &mut col);
                    continue;
                }
                if ch == '"' {
                    advance(&mut i, &mut line, &mut col);
                    closed = true;
                    break;
                }
                s.push(ch);
                advance(&mut i, &mut line, &mut col);
            }
            if !closed {
                return Err(err(sl, sc, "string tidak ditutup"));
            }
            out.push(Tok {
                kind: TokKind::Str(s),
                line: sl,
                col: sc,
            });
            continue;
        }
        if c.is_ascii_alphabetic() || c == '_' {
            let (sl, sc) = (line, col);
            let start = i;
            while i < n && (chars[i].is_ascii_alphanumeric() || chars[i] == '_') {
                advance(&mut i, &mut line, &mut col);
            }
            out.push(Tok {
                kind: TokKind::Ident(chars[start..i].iter().collect()),
                line: sl,
                col: sc,
            });
            continue;
        }
        let (sl, sc) = (line, col);
        // operator dua karakter
        if i + 1 < n {
            let two: String = chars[i..i + 2].iter().collect();
            if matches!(
                two.as_str(),
                "&&" | "||" | "<=" | ">=" | "==" | "!=" | "+=" | "-=" | "*=" | "/=" | "++" | "--"
            ) {
                out.push(Tok {
                    kind: TokKind::Op(two),
                    line: sl,
                    col: sc,
                });
                advance(&mut i, &mut line, &mut col);
                advance(&mut i, &mut line, &mut col);
                continue;
            }
        }
        let kind = match c {
            '(' => TokKind::LParen,
            ')' => TokKind::RParen,
            '{' => TokKind::LBrace,
            '}' => TokKind::RBrace,
            '[' => TokKind::LBracket,
            ']' => TokKind::RBracket,
            ',' => TokKind::Comma,
            ';' => TokKind::Semi,
            '=' => TokKind::Assign,
            '+' | '-' | '*' | '/' | '%' | '<' | '>' | '!' | '^' | '?' | ':' | '.' => {
                TokKind::Op(c.to_string())
            }
            other => {
                let hint = match other {
                    '&' => " (gunakan '&&' untuk AND)",
                    '|' => " (gunakan '||' untuk OR)",
                    _ => "",
                };
                return Err(err(sl, sc, format!("karakter tidak dikenal: '{other}'{hint}")));
            }
        };
        out.push(Tok {
            kind,
            line: sl,
            col: sc,
        });
        advance(&mut i, &mut line, &mut col);
    }
    out.push(Tok {
        kind: TokKind::Eof,
        line,
        col,
    });
    Ok(out)
}
