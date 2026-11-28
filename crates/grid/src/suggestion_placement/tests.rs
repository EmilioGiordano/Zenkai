use super::*;

const SCALES: [f32; 8] = [0.75, 0.9, 1.0, 1.1, 1.25, 1.5, 1.75, 2.0];

#[derive(Clone, Copy)]
struct Board {
    scale: f32,
    window_width: f32,
    window_height: f32,
    panel: f32,
    zoom: f32,
    col: f32,
    row: f32,
    row_height: f32,
    matches: usize,
    highlighted: usize,
    first: usize,
}

impl Board {
    fn new(scale: f32, window_width: f32, window_height: f32) -> Board {
        Board {
            scale,
            window_width,
            window_height,
            panel: 0.0,
            zoom: 1.0,
            col: 1.0,
            row: 2.0,
            row_height: 20.0,
            matches: 5,
            highlighted: 2,
            first: 0,
        }
    }

    fn at(self, col: f32, row: f32) -> Board {
        Board { col, row, ..self }
    }

    fn view(self) -> Rect {
        Rect {
            left: 0.0,
            top: 94.0 * self.scale,
            right: self.window_width - self.panel,
            bottom: self.window_height - 50.0 * self.scale,
        }
    }

    fn cell(self) -> Rect {
        let top = self.view().top + (22.0 + 20.0 * self.row) * self.zoom;
        Rect {
            left: (48.0 + 64.0 * self.col) * self.zoom,
            top,
            right: (48.0 + 64.0 * (self.col + 1.0)) * self.zoom,
            bottom: top + self.row_height * self.zoom,
        }
    }

    fn request(self) -> Request {
        Request {
            rem: 16.0 * self.scale,
            cell: self.cell(),
            view: self.view(),
            window_width: self.window_width,
            window_height: self.window_height,
            matches: self.matches,
            hint: true,
            highlighted: self.highlighted,
            first: self.first,
        }
    }

    fn place(self) -> Placement {
        place(self.request())
    }
}

fn near(actual: f32, expected: f32) -> bool {
    (actual - expected).abs() < 1e-3
}

fn assert_placed(
    name: &str,
    placement: Placement,
    (x, y, width, height): (f32, f32, f32, f32),
    (rows, first, side): (usize, usize, Side),
) {
    let got = (placement.x, placement.y, placement.width, placement.height);
    assert!(
        near(got.0, x) && near(got.1, y) && near(got.2, width) && near(got.3, height),
        "{name}: got {got:?}, want {:?}",
        (x, y, width, height)
    );
    assert_eq!(
        (placement.rows, placement.first, placement.side),
        (rows, first, side),
        "{name}"
    );
}

#[test]
fn height_follows_the_formula_at_every_scale() {
    for scale in SCALES {
        let rem = 16.0 * scale;
        for rows in 1..=8 {
            let formula = 2.0 + rem * (3.25 + 1.25 * rows as f32);
            assert!(near(height(rem, rows, true), formula), "{scale} {rows}");
            let without_hint = 2.0 + rem * (0.5 + 1.25 * rows as f32);
            assert!(
                near(height(rem, rows, false), without_hint),
                "{scale} {rows}"
            );
        }
    }
    assert!(near(height(16.0, 1, true), 74.0));
    assert!(near(height(16.0, 8, true), 214.0));
    assert!(near(height(32.0, 1, true), 146.0));
    assert!(near(height(32.0, 8, true), 426.0));
}

#[test]
fn board_captions_are_the_expected_placements() {
    use Side::{Above, Below};
    let small = Board::new(1.0, 720.0, 480.0);
    let sums = Board {
        matches: 8,
        highlighted: 4,
        ..Board::new(2.0, 900.0, 640.0)
    };
    let cases = [
        (
            "A right edge",
            small.at(9.0, 3.0),
            (392.0, 198.0, 320.0, 154.0),
            (5, 0, Below),
        ),
        (
            "B bottom edge",
            Board {
                matches: 8,
                highlighted: 4,
                ..small.at(2.0, 12.0)
            },
            (176.0, 140.0, 320.0, 214.0),
            (8, 0, Above),
        ),
        (
            "C bottom right 125%",
            Board::new(1.25, 800.0, 560.0).at(8.0, 12.0),
            (392.0, 185.5, 400.0, 192.0),
            (5, 0, Above),
        ),
        (
            "D1 neither side fits",
            sums.at(2.0, 6.0),
            (176.0, 352.0, 640.0, 266.0),
            (4, 1, Below),
        ),
        (
            "D2 highlight inside the window",
            Board {
                highlighted: 2,
                first: 1,
                ..sums.at(2.0, 6.0)
            },
            (176.0, 352.0, 640.0, 266.0),
            (4, 1, Below),
        ),
        (
            "I partly scrolled column",
            small.at(-1.5, 3.0),
            (8.0, 198.0, 320.0, 154.0),
            (5, 0, Below),
        ),
        (
            "J frozen pane",
            small.at(1.0, 1.0),
            (112.0, 158.0, 320.0, 154.0),
            (5, 0, Below),
        ),
        (
            "K row taller than the view",
            Board {
                row_height: 500.0,
                ..small.at(2.0, 2.0)
            },
            (176.0, 40.0, 320.0, 114.0),
            (3, 0, Above),
        ),
        (
            "L grid zoom 300%",
            Board {
                zoom: 3.0,
                ..small.at(1.0, 1.0)
            },
            (336.0, 282.0, 320.0, 154.0),
            (5, 0, Below),
        ),
        (
            "M one row only",
            Board {
                zoom: 0.5,
                ..Board::new(2.0, 900.0, 360.0).at(1.0, 1.0)
            },
            (56.0, 61.0, 640.0, 146.0),
            (1, 2, Above),
        ),
        (
            "E chat panel",
            Board {
                panel: 320.0,
                ..Board::new(1.0, 900.0, 480.0).at(8.0, 3.0)
            },
            (260.0, 198.0, 320.0, 154.0),
            (5, 0, Below),
        ),
        (
            "F chat panel 200%",
            Board {
                panel: 360.0,
                ..Board::new(2.0, 900.0, 700.0).at(3.0, 1.0)
            },
            (8.0, 252.0, 640.0, 306.0),
            (5, 0, Below),
        ),
        (
            "G grid zoom 200%",
            Board {
                zoom: 2.0,
                ..small.at(1.0, 2.0)
            },
            (224.0, 260.0, 320.0, 154.0),
            (5, 0, Below),
        ),
        (
            "H grid zoom 50%",
            Board {
                zoom: 0.5,
                ..small.at(6.0, 6.0)
            },
            (216.0, 177.0, 320.0, 154.0),
            (5, 0, Below),
        ),
        (
            "Scales 100%",
            Board::new(1.0, 1280.0, 800.0),
            (112.0, 178.0, 320.0, 154.0),
            (5, 0, Below),
        ),
        (
            "Scales 125%",
            Board::new(1.25, 1280.0, 800.0),
            (112.0, 201.5, 400.0, 192.0),
            (5, 0, Below),
        ),
        (
            "Scales 150%",
            Board::new(1.5, 1280.0, 800.0),
            (112.0, 225.0, 480.0, 230.0),
            (5, 0, Below),
        ),
        (
            "Scales 200%",
            Board::new(2.0, 1280.0, 800.0),
            (112.0, 252.0, 640.0, 306.0),
            (5, 0, Below),
        ),
    ];
    for (name, board, rect, rest) in cases {
        assert_placed(name, board.place(), rect, rest);
    }
}

#[test]
fn each_vertical_rule_is_reachable_below_and_above() {
    let base = Board::new(1.0, 720.0, 480.0);
    let below_in_view = base.at(1.0, 2.0).place();
    assert_eq!(below_in_view.side, Side::Below);
    assert!(near(below_in_view.y, 198.0));

    let above_in_view = Board {
        matches: 8,
        ..base.at(2.0, 12.0)
    }
    .place();
    assert_eq!((above_in_view.side, above_in_view.rows), (Side::Above, 8));
    assert!(near(above_in_view.y, 140.0));

    let below_cut = Board {
        matches: 8,
        ..Board::new(2.0, 900.0, 640.0).at(2.0, 6.0)
    }
    .place();
    assert_eq!((below_cut.side, below_cut.rows), (Side::Below, 4));

    let below_whole = Board {
        zoom: 3.0,
        ..base.at(1.0, 1.0)
    }
    .place();
    assert_eq!((below_whole.side, below_whole.rows), (Side::Below, 5));

    let tall = Board {
        row_height: 500.0,
        ..base.at(2.0, 2.0)
    }
    .place();
    assert_eq!((tall.side, tall.rows), (Side::Above, 3));

    let above_whole = Request {
        cell: Rect {
            left: 100.0,
            top: 200.0,
            right: 164.0,
            bottom: 310.0,
        },
        ..base.request()
    };
    let above_whole = place(above_whole);
    assert_eq!((above_whole.side, above_whole.rows), (Side::Above, 5));
    assert!(near(above_whole.y, 200.0 - 2.0 - 154.0));
}

#[test]
fn fallback_keeps_one_row_next_to_the_cell_on_the_side_with_more_room() {
    let request = Request {
        rem: 16.0,
        cell: Rect {
            left: 100.0,
            top: 50.0,
            right: 164.0,
            bottom: 70.0,
        },
        view: Rect {
            left: 0.0,
            top: 30.0,
            right: 720.0,
            bottom: 120.0,
        },
        window_width: 720.0,
        window_height: 130.0,
        matches: 3,
        hint: true,
        highlighted: 2,
        first: 0,
    };
    let below = place(request);
    assert_placed(
        "short window",
        below,
        (100.0, 72.0, 320.0, 74.0),
        (1, 2, Side::Below),
    );
    assert!(below.y >= request.cell.bottom + 2.0);
}

#[test]
fn every_placement_keeps_the_cell_visible_and_stays_inside_the_window() {
    for scale in SCALES {
        for (window_width, window_height) in [(1280.0, 800.0), (1920.0, 1080.0)] {
            for panel in [0.0, 360.0] {
                for zoom in [0.5, 1.0, 2.0, 3.0] {
                    for (col, row) in [(0.0, 0.0), (1.0, 2.0), (6.0, 6.0), (12.0, 10.0)] {
                        for matches in [1, 5, 8] {
                            let board = Board {
                                panel,
                                zoom,
                                matches,
                                highlighted: matches - 1,
                                ..Board::new(scale, window_width, window_height).at(col, row)
                            };
                            let view = board.view();
                            let cell = board.cell();
                            if cell.top < view.bottom && cell.left < view.right {
                                check_invariants(board);
                            }
                        }
                    }
                }
            }
        }
    }
}

fn check_invariants(board: Board) {
    let request = board.request();
    let placement = place(request);
    let rem = request.rem;
    let note = format!(
        "scale {} window {}x{} panel {} zoom {} col {} row {} matches {}",
        board.scale,
        board.window_width,
        board.window_height,
        board.panel,
        board.zoom,
        board.col,
        board.row,
        board.matches
    );
    let cell = Rect {
        top: request.cell.top.max(request.view.top),
        bottom: request.cell.bottom.min(request.view.bottom),
        ..request.cell
    };
    let (top, bottom) = (placement.y, placement.y + placement.height);
    assert!(
        near(placement.height, height(rem, placement.rows, true)),
        "{note}"
    );
    assert!(
        bottom <= cell.top || top >= cell.bottom,
        "covers the cell: {note}"
    );
    assert!(placement.x >= 8.0 - 1e-3, "left margin: {note}");
    assert!(
        placement.x + placement.width <= board.window_width - 8.0 + 1e-3,
        "right margin: {note}"
    );
    assert!(
        bottom <= board.window_height - 8.0 + 1e-3 || placement.side == Side::Above,
        "{note}"
    );
    assert!(
        top >= 34.0 * board.scale - 1e-3 || placement.side == Side::Below,
        "{note}"
    );
    assert!((1..=board.matches).contains(&placement.rows), "{note}");
    assert!(placement.first + placement.rows <= board.matches, "{note}");
    assert!(
        (placement.first..placement.first + placement.rows).contains(&board.highlighted),
        "{note}"
    );
}

#[test]
fn horizontal_rules_h1_h2_h3() {
    let view = Rect {
        left: 100.0,
        top: 0.0,
        right: 700.0,
        bottom: 400.0,
    };
    assert!(near(left_edge(60.0, view, 320.0, 800.0), 100.0));
    assert!(near(left_edge(250.0, view, 320.0, 800.0), 250.0));
    assert!(near(left_edge(600.0, view, 320.0, 800.0), 380.0));
    assert!(near(left_edge(300.0, view, 640.0, 800.0), 100.0));
    let narrow = Rect {
        left: 0.0,
        right: 300.0,
        ..view
    };
    assert!(near(left_edge(-48.0, narrow, 320.0, 800.0), 8.0));
    assert!(near(left_edge(0.0, narrow, 320.0, 330.0), 8.0));
    let wide = Rect {
        right: 800.0,
        ..view
    };
    assert!(near(left_edge(790.0, wide, 320.0, 800.0), 472.0));
}

#[test]
fn the_first_visible_row_moves_only_when_the_highlight_leaves_it() {
    let cut = Board::new(2.0, 900.0, 640.0).at(2.0, 6.0);
    let first_after = |first: usize, highlighted: usize, matches: usize| {
        let placement = Board {
            matches,
            highlighted,
            first,
            ..cut
        }
        .place();
        (placement.rows, placement.first)
    };
    assert_eq!(first_after(0, 4, 8), (4, 1));
    assert_eq!(first_after(1, 2, 8), (4, 1));
    assert_eq!(first_after(1, 1, 8), (4, 1));
    assert_eq!(first_after(1, 0, 8), (4, 0));
    assert_eq!(first_after(0, 7, 8), (4, 4));
    assert_eq!(first_after(6, 2, 8), (4, 2));
    assert_eq!(first_after(3, 3, 4), (4, 0));
}
