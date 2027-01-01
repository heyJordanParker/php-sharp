use std::collections::HashMap;

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum Field {
    Name,
    Age,
    Seats,
    Note,
}

impl Field {
    fn value(self) -> &'static str {
        match self {
            Self::Name => "name",
            Self::Age => "age",
            Self::Seats => "seats",
            Self::Note => "note",
        }
    }
}

enum Problem {
    Missing(Field),
    TooLong(Field, usize),
    NoNumber(Field, String),
    OutOfRange(Field, i64, i64),
}

impl Problem {
    fn text(&self) -> String {
        match self {
            Self::Missing(field) => format!("{} is missing", field.value()),
            Self::TooLong(field, most) => format!("{} has more than {most} letters", field.value()),
            Self::NoNumber(field, given) => format!("{} is no number: {given}", field.value()),
            Self::OutOfRange(field, least, most) => format!("{} is not from {least} to {most}", field.value()),
        }
    }
}

#[allow(dead_code)]
struct Signup {
    name: String,
    age: i64,
    seats: i64,
    note: Option<String>,
}

struct Form {
    fields: HashMap<Field, String>,
    problems: Vec<Problem>,
}

impl Form {
    fn text(&mut self, field: Field, most: usize) -> String {
        let given = self.fields.get(&field).map_or("", |given| given.trim()).to_owned();
        if given.is_empty() {
            self.problems.push(Problem::Missing(field));
        } else if given.chars().count() > most {
            self.problems.push(Problem::TooLong(field, most));
        }
        given
    }

    fn number(&mut self, field: Field, least: i64, most: i64) -> i64 {
        let Some(given) = self.fields.get(&field) else {
            self.problems.push(Problem::Missing(field));
            return least;
        };
        match given.parse::<i64>() {
            Ok(number) => {
                if number < least || number > most {
                    self.problems.push(Problem::OutOfRange(field, least, most));
                }
                number
            }
            Err(_) => {
                self.problems.push(Problem::NoNumber(field, given.clone()));
                least
            }
        }
    }

    fn signup(mut self) -> Result<Signup, Vec<Problem>> {
        let signup = Signup {
            name: self.text(Field::Name, 20),
            age: self.number(Field::Age, 18, 120),
            seats: self.number(Field::Seats, 1, 8),
            note: self.fields.get(&Field::Note).cloned(),
        };
        if self.problems.is_empty() { Ok(signup) } else { Err(self.problems) }
    }
}

fn fields(seed: usize) -> HashMap<Field, String> {
    let names = ["Ada", "Grace Hopper", "", "Margaret Heafield Hamilton", " Linus "];
    let mut fields = HashMap::from([(Field::Name, names[seed % 5].to_owned())]);
    if seed % 7 != 0 {
        fields.insert(Field::Age, if seed % 11 == 0 { "old".to_owned() } else { format!("{}", seed % 140) });
    }
    if seed % 13 != 0 {
        fields.insert(Field::Seats, format!("{}", seed / 16 % 10));
    }
    if seed % 3 == 0 {
        fields.insert(Field::Note, format!("seat {}", seed % 100));
    }
    fields
}

fn main() {
    let mut seed = 3usize;
    let (mut seats, mut taken, mut notes) = (0, 0, 0);
    let mut problems: HashMap<String, usize> = HashMap::new();
    for _ in 0..40000 {
        seed = seed * 16807 % 2147483647;
        match (Form { fields: fields(seed), problems: Vec::new() }).signup() {
            Ok(signup) => {
                taken += 1;
                seats += signup.seats;
                notes += signup.note.map_or(0, |note| note.chars().count());
            }
            Err(found) => {
                for problem in found {
                    *problems.entry(problem.text()).or_default() += 1;
                }
            }
        }
    }
    println!("{taken} signups, {seats} seats, {notes} letters of notes");
    let mut texts: Vec<_> = problems.into_iter().collect();
    texts.sort();
    for (text, count) in texts {
        println!("{text}: {count}");
    }
}
