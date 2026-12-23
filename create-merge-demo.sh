#!/bin/sh
set -eu

# Keep commits and the index independent of the caller's repository.
unset GIT_DIR GIT_WORK_TREE GIT_INDEX_FILE GIT_COMMON_DIR GIT_OBJECT_DIRECTORY
export GIT_CONFIG_GLOBAL=/dev/null GIT_CONFIG_NOSYSTEM=1
demo=$(mktemp -d "${TMPDIR:-/tmp}/ratm-demo.XXXXXX")
cd "$demo"
printf 'Demo repository: %s\n' "$PWD"

git init -q -b main
git config --local user.name 'Twig Sloth'
git config --local user.email 'twig@example.invalid'
git config --local merge.conflictStyle diff3

menu() {
    cat > cafe.py <<EOF
from specials import SPECIALS

CAFE_NAME = "$1"


def show_menu():
    print(CAFE_NAME)
    for drink in SPECIALS:
        print(f"  {drink}")


if __name__ == "__main__":
    show_menu()
    print("$2")
EOF
    cat > specials.py <<EOF
SPECIALS = [
    "Espresso",
    "$3",
]
EOF
    git add cafe.py specials.py
    git commit -qm "$4"
}

menu "Twig's Cafe" "Welcome!" "Tea" "Open the cafe"
git checkout -qb evening
menu "Moonlight Cafe" "Good evening!" "Hot chocolate" "Add the evening menu"
git checkout -q main
menu "Sunrise Cafe" "Good morning!" "Iced latte" "Add the morning menu"

# A conflicted merge exits 1. Check the actual unmerged paths as well.
status=0
git merge --no-edit evening || status=$?
if [ "$status" -ne 1 ] || [ "$(git diff --name-only --diff-filter=U)" != "$(printf 'cafe.py\nspecials.py')" ]; then
    echo "Expected merge conflicts in cafe.py and specials.py." >&2
    exit 1
fi

printf '\nConflicts ready! Open %s and press Alt+9.\n' "$PWD"
echo 'Try Current and Incoming in cafe.py, then Append both in specials.py.'
echo 'After saving and staging both files, run python3 cafe.py to see your menu.'
