fn main() {
    let mut args = std::env::args_os().skip(1);
    let from = args.next().unwrap();
    let to = args.next().unwrap();
    xiaoqiu::dictionary::build(from.as_ref(), to.as_ref()).unwrap();
}
