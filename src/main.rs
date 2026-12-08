mod error;
mod lexer;
mod token;

use token::TokenKind;

fn main() {
    let src = "PLACEHOLDER_YAY";
    let mut lexer = lexer::Lexer::new(src);
    loop {
        match lexer.next_token() {
            Ok(t) => {
                println!("{:?}", t);
                if t.kind == TokenKind::Eof {
                    break;
                }
            }
            Err(e) => {
                println!("{}", e);
                break;
            }
        }
    }
}
