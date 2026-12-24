//! Lecture des arguments, sans dépendance externe.

pub const HELP: &str = r#"Analyse le poids d'un dossier et affiche une arborescence par taille.

Usage : sud_weight [dossier] [options]

  -p, --dossier DOSSIER   Dossier à analyser (alternative à l'argument positionnel)
  -d, --depth N           Profondeur affichée (0 = racine seule) ; alias --max-depth
      --no-depth-limit    Affiche toute l'arborescence
  -t, --top N             Affiche les N fichiers les plus lourds (0 = désactivé)
      --exclude           Ignore les dossiers/fichiers techniques (.git, node_modules...)
      --no-exclude        N'ignore rien
      --no-interactive    Ne pose aucune question (valeurs par défaut : tout, sans top)
  -h, --help              Affiche cette aide

Sans option, le programme pose les questions une par une.
Exemple : sud_weight "C:\Users\Moi\Documents" --depth 2 --top 10 --exclude"#;

#[derive(Debug, Default, PartialEq, Eq)]
pub struct Args {
    pub folder: Option<String>,
    pub depth: Option<usize>,
    pub no_depth_limit: bool,
    pub top: Option<usize>,
    pub exclude: Option<bool>,
    pub no_interactive: bool,
    pub help: bool,
}

/// Retire les espaces et guillemets ajoutés par un glisser-déposer.
pub fn clean_path(value: &str) -> String {
    value
        .trim()
        .trim_matches(|c| c == '"' || c == '\'')
        .to_string()
}

fn parse_number(option: &str, value: &str) -> Result<usize, String> {
    value
        .trim()
        .parse()
        .map_err(|_| format!("{option} : la valeur doit être un nombre entier positif ou nul."))
}

pub fn parse(arguments: impl IntoIterator<Item = String>) -> Result<Args, String> {
    let mut args = Args::default();
    let mut positional: Option<String> = None;
    let mut named: Option<String> = None;
    let mut only_positional = false;
    let mut iter = arguments.into_iter();

    while let Some(argument) = iter.next() {
        if only_positional || !argument.starts_with('-') || argument == "-" {
            if positional.replace(argument).is_some() {
                return Err("Un seul dossier peut être analysé à la fois.".into());
            }
            continue;
        }
        let (name, inline) = match argument.split_once('=') {
            Some((name, value)) if name.starts_with("--") => (name, Some(value.to_string())),
            _ => (argument.as_str(), None),
        };
        let has_inline = inline.is_some();
        let mut value = || {
            inline
                .clone()
                .or_else(|| iter.next())
                .ok_or_else(|| format!("{name} : valeur manquante."))
        };
        let mut takes_value = true;
        match name {
            "-p" | "--dossier" => named = Some(value()?),
            "-d" | "--depth" | "--max-depth" => args.depth = Some(parse_number(name, &value()?)?),
            "-t" | "--top" => args.top = Some(parse_number(name, &value()?)?),
            _ => {
                takes_value = false;
                match name {
                    "--no-depth-limit" => args.no_depth_limit = true,
                    "--no-interactive" => args.no_interactive = true,
                    "-h" | "--help" => args.help = true,
                    "--" => only_positional = true,
                    "--exclude" | "--no-exclude" => {
                        let exclude = name == "--exclude";
                        if args.exclude.is_some_and(|previous| previous != exclude) {
                            return Err("--exclude et --no-exclude sont incompatibles.".into());
                        }
                        args.exclude = Some(exclude);
                    }
                    _ => return Err(format!("Option inconnue : {name}")),
                }
            }
        }
        if has_inline && !takes_value {
            return Err(format!("{name} n'accepte pas de valeur."));
        }
    }

    if args.depth.is_some() && args.no_depth_limit {
        return Err("--depth et --no-depth-limit sont incompatibles.".into());
    }
    let positional = positional.map(|path| clean_path(&path));
    let named = named.map(|path| clean_path(&path));
    if let (Some(first), Some(second)) = (&positional, &named) {
        if first != second {
            return Err("Le dossier est indiqué deux fois avec deux valeurs différentes.".into());
        }
    }
    args.folder = named.or(positional).filter(|path| !path.is_empty());
    Ok(args)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(arguments: &[&str]) -> Result<Args, String> {
        parse(arguments.iter().map(|value| value.to_string()))
    }

    #[test]
    fn options_completes() {
        let args = run(&["\"C:\\x y\"", "-d", "2", "--top=10", "--exclude"]).unwrap();
        assert_eq!(args.folder.as_deref(), Some("C:\\x y"));
        assert_eq!((args.depth, args.top), (Some(2), Some(10)));
        assert_eq!(args.exclude, Some(true));
        assert!(
            run(&["a", "-p", "a", "--no-interactive"])
                .unwrap()
                .no_interactive
        );
        assert_eq!(run(&["--", "-d"]).unwrap().folder.as_deref(), Some("-d"));
    }

    #[test]
    fn arguments_refuses() {
        for arguments in [
            &["--top", "-1"][..],
            &["--depth", "texte"],
            &["--depth"],
            &["a", "-p", "b"],
            &["a", "b"],
            &["-d", "1", "--no-depth-limit"],
            &["--exclude", "--no-exclude"],
            &["--exclude=oui"],
            &["--inconnu"],
        ] {
            assert!(run(arguments).is_err(), "{arguments:?}");
        }
    }
}
