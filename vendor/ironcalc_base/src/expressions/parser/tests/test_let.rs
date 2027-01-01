use crate::expressions::parser::stringify::{to_english_string, to_excel_string};
use crate::expressions::parser::tests::utils::new_parser;
use crate::expressions::parser::{Child, Node};
use crate::expressions::token;
use crate::expressions::types::CellReferenceRC;
use std::collections::HashMap;

#[test]
fn names_are_parsed_correctly() {
    let worksheets = vec!["Sheet1".to_string()];
    let mut parser = new_parser(worksheets, vec![], HashMap::new());

    // Reference cell is Sheet1!A1
    let cell_reference = CellReferenceRC {
        sheet: "Sheet1".to_string(),
        row: 1,
        column: 1,
    };
    let t = parser.parse("LET(x,1,adam,2,x+adam)", &cell_reference);
    let expected = Node::FunctionKind {
        kind: crate::functions::Function::Let,
        args: vec![
            Node::NamedVariableKind {
                name: "x".to_string(),
                id: None,
            },
            Node::NumberKind(1.0),
            Node::NamedVariableKind {
                name: "adam".to_string(),
                id: None,
            },
            Node::NumberKind(2.0),
            Node::OpSumKind {
                kind: token::OpSum::Add,
                left: Child::new(Node::NamedVariableKind {
                    name: "x".to_string(),
                    id: None,
                }),
                right: Child::new(Node::NamedVariableKind {
                    name: "adam".to_string(),
                    id: None,
                }),
            },
        ],
    };
    assert_eq!(t, expected);
}

// The value of a variable is written before there is one, so it still reads the defined name.
#[test]
fn a_variable_hides_the_defined_name_called_like_it() {
    let context = CellReferenceRC {
        sheet: "Sheet1".to_string(),
        row: 1,
        column: 1,
    };
    let names = vec![
        ("rate".to_string(), None, "0.21".to_string()),
        ("Twice".to_string(), Some(0), "LAMBDA(x,x*2)".to_string()),
    ];
    let mut parser = new_parser(vec!["Sheet1".to_string()], names, HashMap::new());
    for (formula, stored, saved) in [
        (
            "LET(rate,2,rate+1)",
            "LET(rate,2,rate+1)",
            "_xlfn.LET(_xlpm.rate,2,_xlpm.rate+1)",
        ),
        (
            "LET(Rate,rate*2,SUM(rate,1))",
            "LET(Rate,rate*2,SUM(Rate,1))",
            "_xlfn.LET(_xlpm.Rate,rate*2,SUM(_xlpm.Rate,1))",
        ),
        (
            "LET(x,rate,rate,x+rate,rate*x)",
            "LET(x,rate,rate,x+rate,rate*x)",
            "_xlfn.LET(_xlpm.x,rate,_xlpm.rate,_xlpm.x+rate,_xlpm.rate*_xlpm.x)",
        ),
        (
            "LET(rate,1,LET(rate,rate+1,rate))",
            "LET(rate,1,LET(rate,rate+1,rate))",
            "_xlfn.LET(_xlpm.rate,1,_xlfn.LET(_xlpm.rate,_xlpm.rate+1,_xlpm.rate))",
        ),
        (
            "LAMBDA(rate,rate*2)(rate)",
            "LAMBDA(rate,rate*2)(rate)",
            "_xlfn.LAMBDA(_xlpm.rate,_xlpm.rate*2)(rate)",
        ),
        (
            "LET(TWICE,LAMBDA(x,x*3),SUM(twice(RATE)))",
            "LET(TWICE,LAMBDA(x,x*3),SUM(TWICE(RATE)))",
            "_xlfn.LET(_xlpm.TWICE,_xlfn.LAMBDA(_xlpm.x,_xlpm.x*3),SUM(_xlpm.TWICE(RATE)))",
        ),
        (
            "LET(twice,LAMBDA(x,twice(x)),twice(1))",
            "LET(twice,LAMBDA(x,twice(x)),twice(1))",
            "_xlfn.LET(_xlpm.twice,_xlfn.LAMBDA(_xlpm.x,twice(_xlpm.x)),_xlpm.twice(1))",
        ),
        (
            "LAMBDA(Twice,twice(rate))(TWICE)",
            "LAMBDA(Twice,Twice(rate))(TWICE)",
            "_xlfn.LAMBDA(_xlpm.Twice,_xlpm.Twice(rate))(TWICE)",
        ),
        (
            "LET(twice,LAMBDA(x,x*3),twice(rate))",
            "LET(twice,LAMBDA(x,x*3),twice(rate))",
            "_xlfn.LET(_xlpm.twice,_xlfn.LAMBDA(_xlpm.x,_xlpm.x*3),_xlpm.twice(rate))",
        ),
    ] {
        let node = parser.parse(formula, &context);
        assert_eq!(to_english_string(&node, &context), stored);
        assert_eq!(to_excel_string(&node, &context), saved);
        let read = parser.parse(saved, &context);
        assert_eq!(read, node, "{saved}");
    }
}
