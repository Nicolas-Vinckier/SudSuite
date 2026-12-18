"""Saisies et affichages communs aux outils SudMedia."""

from collections.abc import Collection, Iterable

from SudCore.console import ask_path


def paths_or_prompt(paths: list[str], prompt: str) -> list[str]:
    """Conserve les arguments ou demande un chemin interactif."""
    if paths:
        return paths
    path = ask_path(prompt)
    return [path] if path is not None else []


def ask_menu_choice(prompt: str, choices: Collection[str]) -> str:
    """Répète la saisie jusqu'à sélection d'une option."""
    while True:
        answer = input(prompt).strip()
        if answer in choices:
            return answer


def ask_yes_no(
    prompt: str, default: bool, *, invalid_message: str, numeric: bool = False
) -> bool:
    suffix = "O/n" if default else "o/N"
    yes = {"o", "oui", "y", "yes"}
    no = {"n", "non", "no"}
    if numeric:
        yes.add("1")
        no.update(("0", "2"))
    while True:
        answer = input(f"{prompt} ({suffix}) : ").strip().lower()
        if not answer:
            return default
        if answer in yes:
            return True
        if answer in no:
            return False
        print(invalid_message)


def print_summary(lines: Iterable[str], *, width: int = 52) -> None:
    separator = "=" * width
    print("\n" + separator)
    for line in lines:
        print(line)
    print(separator)
