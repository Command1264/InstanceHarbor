use instanceharbor::dispatch;

fn main() {
    #[cfg(windows)]
    let _installation = match instanceharbor::installation::acquire() {
        Ok(lease) => lease,
        Err(error) => {
            eprintln!("{error}");
            std::process::exit(1);
        }
    };
    let mut arguments: Vec<_> = std::env::args().skip(1).collect();
    // Setup runs this copy from its temporary folder to talk to the installed version.
    if arguments.first().is_some_and(|verb| verb == "setup-probe") {
        match instanceharbor::setup_probe::run(&arguments[1..]) {
            Ok(word) => print!("{word}"),
            Err(error) => {
                eprintln!("{error}");
                std::process::exit(1);
            }
        }
        return;
    }
    if arguments.as_slice() == ["--version"] {
        println!("{}", instanceharbor::about::cli_version(instanceharbor::desktop_channel::TITLE));
        return;
    }
    let plain_list = arguments.len() == 2 && arguments[1] == "list";
    if plain_list {
        arguments.push("--details".into());
    }
    let result = dispatch(&arguments);
    match result {
        Ok(result) => {
            if plain_list {
                if let Some(issues) = result["issues"].as_array() {
                    for issue in issues {
                        eprintln!("Instance registration or state unavailable: {issue}");
                    }
                }
                println!("{}", result["rows"]);
            } else {
                println!("{result}");
            }
            let verdict = match arguments.get(1).map(String::as_str) {
                Some("doctor" | "defaults-diff") => Some("ok"),
                Some("admin-verify") => Some("verified"),
                _ => None,
            };
            if verdict.is_some_and(|key| result[key] != true) {
                std::process::exit(1);
            }
        }
        Err(error) => {
            eprintln!("{error}");
            std::process::exit(1);
        }
    }
}
