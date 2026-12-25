#!/bin/sh
# Prints the license of µBattery and those of the libraries inside it, each text once: most of them
# ask for it to travel with the app. bundle.sh puts the result in Contents/Resources.
set -eu
cd "$(dirname "$0")/.."

cat LICENSE - <<'END'

----------------------------------------

µBattery contains the libraries listed here, each with its version, its license and the address of
its source code. The text of every license follows the libraries it belongs to.

It also contains the standard library of Rust (https://github.com/rust-lang/rust), used under the
Apache License 2.0, which is among these texts.
END

cargo tree --locked --target aarch64-apple-darwin -e normal --prefix none -f '{p} | {l} | {r}' |
    sed -e 's/ (\*)$//' -e 's/ (proc-macro)//' | grep -v '^ubattery ' | sort -u |
    LC_ALL=C awk -F ' [|] ' -v crates="${CARGO_HOME:-$HOME/.cargo}/registry/src" '
        function read(file,    line, text) {
            while ((getline line < file) > 0) text = text line "\n"
            close(file)
            return text
        }
        function add(text) {
            if (!(text in libraries)) texts[++count] = text
            libraries[text] = libraries[text] $0 "\n"
        }
        function refuse(why) {
            print why ": " $0 > "/dev/stderr"
            bad = 1
        }
        BEGIN {
            mit = read("LICENSE")
            mit = substr(mit, index(mit, "Permission is"))
        }
        {
            split($1, name, " v")
            source = crates "/*/" name[1] "-" name[2]
            # Code copied from elsewhere keeps its own license next to it, under src.
            find = "{ find " source " -maxdepth 1 -type f \\( -iname \"*licen[cs]e*\" " \
                "-o -iname \"copy*\" -o -iname \"notice*\" \\); " \
                "find " source "/src -type f -name \"LICENSE*\"; } 2> /dev/null | sort"
            found = 0
            while ((find | getline file) > 0) {
                text = read(file)
                if (file ~ /LICENSE-APACHE$/) apache = text
                add(text)
                found = 1
            }
            close(find)
            # Some packages only name their license: these get its standard text.
            if (!found && system("ls -d " source " > /dev/null 2>&1")) refuse("Source not found")
            else if (!found && $2 ~ /MIT/) add(mit)
            else if (!found && $2 ~ /Apache-2.0/ && apache) add(apache)
            else if (!found) refuse("License text not found")
            # Its conditions would extend to the whole app.
            if ($2 ~ /GPL/) refuse("GPL library")
        }
        END {
            for (i = 1; i <= count; i++)
                print "\n----------------------------------------\n" libraries[texts[i]] "\n" texts[i]
            exit bad || !count
        }'
