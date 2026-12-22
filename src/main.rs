mod ast;
mod error;
mod lexer;
mod parser;
mod token;

use std::{env, fs, process};

use error::Diagnostic;

fn run(source: &str) -> Result<ast::Block, Diagnostic> {
    let tokens = lexer::Lexer::new(source).tokenize()?;
    parser::Parser::new(tokens).parse_program()
}

fn main() {
    let path = match env::args().nth(1) {
        Some(path) => path,
        None => {
            eprintln!("usage: spbf <file.spbf>");
            process::exit(2);
        }
    };
    let source = match fs::read_to_string(&path) {
        Ok(source) => source,
        Err(e) => {
            eprintln!("can't read {}: {}", path, e);
            process::exit(1);
        }
    };
    match run(&source) {
        Ok(program) => println!("{:#?}", program),
        Err(e) => {
            eprintln!("{}", e);
            process::exit(1);
        }
    }
}
