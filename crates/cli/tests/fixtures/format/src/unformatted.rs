pub fn add(a:i32,b:i32)->i32{
    a+b
}

pub fn middle() -> &'static str {
    // These lines are formatted, and far enough from both changes
    // that rustfmt prints two separate hunks for this file.
    let first = "one";
    let second = "two";
    if first.len() > second.len() {
        first
    } else {
        second
    }
}

pub fn greet(name: &str) -> String {
    format!("hello {}",name)
}
