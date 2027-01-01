#[derive(Clone, Copy, PartialEq)]
enum Colour {
    White,
    Black,
}

impl Colour {
    fn other(self) -> Self {
        if self == Self::White { Self::Black } else { Self::White }
    }
}

#[derive(Clone, Copy)]
enum Piece {
    Pawn(Colour),
    Knight(Colour),
    Bishop(Colour),
    Rook(Colour),
    Queen(Colour),
    King(Colour),
}

impl Piece {
    fn owner(self) -> Colour {
        match self {
            Self::Pawn(colour)
            | Self::Knight(colour)
            | Self::Bishop(colour)
            | Self::Rook(colour)
            | Self::Queen(colour)
            | Self::King(colour) => colour,
        }
    }

    fn worth(self) -> i64 {
        match self {
            Self::Pawn(_) => 100,
            Self::Knight(_) => 320,
            Self::Bishop(_) => 330,
            Self::Rook(_) => 500,
            Self::Queen(_) => 900,
            Self::King(_) => 20000,
        }
    }
}

struct Move {
    from: usize,
    to: usize,
}

struct Board {
    squares: Vec<Option<Piece>>,
    turn: Colour,
    visited: usize,
}

const DIAGONAL: [(i64, i64); 4] = [(1, 1), (1, -1), (-1, 1), (-1, -1)];
const STRAIGHT: [(i64, i64); 4] = [(1, 0), (-1, 0), (0, 1), (0, -1)];
const EVERY: [(i64, i64); 8] = [(1, 1), (1, -1), (-1, 1), (-1, -1), (1, 0), (-1, 0), (0, 1), (0, -1)];
const JUMPS: [(i64, i64); 8] = [(1, 2), (2, 1), (-1, 2), (-2, 1), (1, -2), (2, -1), (-1, -2), (-2, -1)];

impl Board {
    fn new(turn: Colour) -> Self {
        let mut squares = vec![None; 64];
        for file in 0..8 {
            squares[8 + file] = Some(Piece::Pawn(Colour::White));
            squares[48 + file] = Some(Piece::Pawn(Colour::Black));
            squares[file] = Some(Self::officer(file, Colour::White));
            squares[56 + file] = Some(Self::officer(file, Colour::Black));
        }
        Self { squares, turn, visited: 0 }
    }

    fn officer(file: usize, colour: Colour) -> Piece {
        match file {
            0 | 7 => Piece::Rook(colour),
            1 | 6 => Piece::Knight(colour),
            2 | 5 => Piece::Bishop(colour),
            3 => Piece::Queen(colour),
            _ => Piece::King(colour),
        }
    }

    fn moves(&self) -> Vec<Move> {
        let mut moves = Vec::new();
        for from in 0..64 {
            let Some(piece) = self.squares[from] else { continue };
            if piece.owner() != self.turn {
                continue;
            }
            match piece {
                Piece::Pawn(_) => self.pawn(from, &mut moves),
                Piece::Knight(_) => self.steps(from, &JUMPS, 1, &mut moves),
                Piece::Bishop(_) => self.steps(from, &DIAGONAL, 7, &mut moves),
                Piece::Rook(_) => self.steps(from, &STRAIGHT, 7, &mut moves),
                Piece::Queen(_) => self.steps(from, &EVERY, 7, &mut moves),
                Piece::King(_) => self.steps(from, &EVERY, 1, &mut moves),
            }
        }
        moves
    }

    fn pawn(&self, from: usize, moves: &mut Vec<Move>) {
        let (ahead, start) = if self.turn == Colour::White { (8, 1) } else { (-8, 6) };
        let to = from as i64 + ahead;
        if !(0..64).contains(&to) {
            return;
        }
        if self.squares[to as usize].is_none() {
            moves.push(Move { from, to: to as usize });
            if from / 8 == start && self.squares[(to + ahead) as usize].is_none() {
                moves.push(Move { from, to: (to + ahead) as usize });
            }
        }
        for side in [-1, 1] {
            let file = from as i64 % 8 + side;
            if !(0..8).contains(&file) {
                continue;
            }
            if self.squares[(to + side) as usize].is_some_and(|taken| taken.owner() != self.turn) {
                moves.push(Move { from, to: (to + side) as usize });
            }
        }
    }

    fn steps(&self, from: usize, ways: &[(i64, i64)], most: usize, moves: &mut Vec<Move>) {
        for (across, up) in ways {
            let mut file = from as i64 % 8 + across;
            let mut rank = from as i64 / 8 + up;
            let mut step = 0;
            while step < most && (0..8).contains(&file) && (0..8).contains(&rank) {
                let to = (rank * 8 + file) as usize;
                if let Some(there) = self.squares[to] {
                    if there.owner() != self.turn {
                        moves.push(Move { from, to });
                    }
                    break;
                }
                moves.push(Move { from, to });
                file += across;
                rank += up;
                step += 1;
            }
        }
    }

    fn score(&self) -> i64 {
        self.squares
            .iter()
            .flatten()
            .map(|piece| if piece.owner() == self.turn { piece.worth() } else { -piece.worth() })
            .sum()
    }

    fn best(&mut self, depth: usize, least: i64, most: i64) -> i64 {
        self.visited += 1;
        if depth == 0 {
            return self.score();
        }
        let mut floor = least;
        for Move { from, to } in self.moves() {
            let (moved, taken) = (self.squares[from], self.squares[to]);
            self.squares[to] = moved;
            self.squares[from] = None;
            self.turn = self.turn.other();
            let found =
                if matches!(taken, Some(Piece::King(_))) { 20000 } else { -self.best(depth - 1, -most, -floor) };
            self.turn = self.turn.other();
            self.squares[from] = moved;
            self.squares[to] = taken;
            floor = floor.max(found);
            if floor >= most {
                break;
            }
        }
        floor
    }
}

fn main() {
    let mut board = Board::new(Colour::White);
    let best = board.best(5, -100000, 100000);
    println!("{best} {}", board.visited);
}
