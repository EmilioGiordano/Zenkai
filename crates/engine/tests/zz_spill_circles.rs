#![allow(clippy::unwrap_used, clippy::needless_range_loop)]
use ironcalc::base::UserModel;

struct Random(u64);
impl Random {
    fn below(&mut self, bound: u64) -> u64 {
        self.0 = self
            .0
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        (self.0 >> 33) % bound
    }
    fn cell(&mut self) -> String {
        let column = char::from(b'A' + u8::try_from(self.below(5)).unwrap());
        format!("{column}{}", 1 + self.below(6))
    }
    fn input(&mut self) -> String {
        match self.below(14) {
            0..=2 => (1 + self.below(3)).to_string(),
            3 | 4 => format!("={}+{}", self.cell(), self.cell()),
            5 => format!("=IFERROR({},2)", self.cell()),
            6 => format!("=SUM({}:{})", self.cell(), self.cell()),
            7 | 8 => format!("=SEQUENCE(MAX(1,MIN(3,{})))", self.cell()),
            9 | 10 => format!("=SEQUENCE(1,MAX(1,MIN(3,{})))", self.cell()),
            11 => format!("=SEQUENCE(IF({}>1,1,2))", self.cell()),
            12 => format!("=IFERROR(SEQUENCE({}),1)", self.cell()),
            _ => format!("=IF({}>1,{},2)", self.cell(), self.cell()),
        }
    }
}
type Cells = Vec<(i32, i32, String)>;
fn texts(model: &UserModel) -> Vec<String> {
    let mut t = Vec::new();
    for r in 1..=10 {
        for c in 1..=8 {
            t.push(model.get_formatted_cell_value(0, r, c).unwrap());
        }
    }
    t
}
fn typed(cells: &Cells) -> UserModel<'static> {
    let mut m = UserModel::new_empty("m", "en", "UTC", "en").unwrap();
    for (r, c, t) in cells {
        m.set_user_input(0, *r, *c, t).unwrap();
    }
    m
}
fn again(m: &UserModel) -> UserModel<'static> {
    let mut f = UserModel::from_bytes(&m.to_bytes(), "en").unwrap();
    f.evaluate();
    f
}
const KINDS: [&str; 5] = ["again", "reversed", "rotated", "paused", "undo_redo"];
fn other(kind: usize, cells: &Cells, m: &UserModel) -> Vec<String> {
    match kind {
        0 => texts(&again(m)),
        1 => {
            let mut x = cells.clone();
            x.reverse();
            texts(&typed(&x))
        }
        2 => {
            let mut x = cells.clone();
            let n = x.len() / 2;
            x.rotate_left(n);
            texts(&typed(&x))
        }
        3 => {
            let mut p = UserModel::new_empty("m", "en", "UTC", "en").unwrap();
            p.pause_evaluation();
            for (r, c, t) in cells {
                p.set_user_input(0, *r, *c, t).unwrap();
            }
            p.resume_evaluation();
            p.evaluate();
            texts(&p)
        }
        _ => {
            let mut u = typed(cells);
            u.undo().unwrap();
            u.redo().unwrap();
            texts(&u)
        }
    }
}
fn contended(m: &UserModel) -> bool {
    texts(m).iter().any(|t| t == "#SPILL!")
}
fn differs(kind: usize, cells: &Cells) -> bool {
    let m = typed(cells);
    texts(&m) != other(kind, cells, &m)
}
fn show(cells: &Cells, m: &UserModel, o: &[String]) {
    for (r, c, t) in cells {
        eprintln!("    {}{r} {t}", char::from(b'A' + *c as u8 - 1));
    }
    for (i, (a, b)) in texts(m).iter().zip(o).enumerate() {
        if a != b {
            eprintln!(
                "      {}{}: {a:?} / {b:?}",
                char::from(b'A' + (i % 8) as u8),
                i / 8 + 1
            );
        }
    }
}
#[test]
fn zz_explore_755() {
    for kind in 0..KINDS.len() {
        let (mut bad, mut bad_spill, mut shown, mut circ) = (0, 0, 0, 0);
        for seed in 0..20_000u64 {
            let mut random = Random(seed);
            let mut cells: Cells = Vec::new();
            for _ in 0..(3 + random.below(9)) {
                let (r, c) = (1 + random.below(6) as i32, 1 + random.below(5) as i32);
                let t = random.input();
                if !cells.iter().any(|x| (x.0, x.1) == (r, c)) {
                    cells.push((r, c, t));
                }
            }
            let m = typed(&cells);
            circ += u32::from(texts(&m).iter().any(|t| t == "#CIRC!"));
            if !differs(kind, &cells) {
                continue;
            }
            let mut i = 0;
            while i < cells.len() {
                let mut less = cells.clone();
                less.remove(i);
                if !less.is_empty() && differs(kind, &less) {
                    cells = less;
                    i = 0;
                } else {
                    i += 1;
                }
            }
            let m = typed(&cells);
            let o = other(kind, &cells, &m);
            if contended(&m) || o.iter().any(|t| t == "#SPILL!") {
                bad_spill += 1;
                if bad_spill > 2 {
                    continue;
                }
            } else {
                bad += 1;
                shown += 1;
                if shown > 6 {
                    continue;
                }
            }
            eprintln!("  -- {} seed {seed}", KINDS[kind]);
            show(&cells, &m, &o);
        }
        eprintln!(
            "== {}: {bad} differ, {bad_spill} with a blocked spill, {circ} with circles, of 20000",
            KINDS[kind]
        );
    }
    panic!("explore");
}
