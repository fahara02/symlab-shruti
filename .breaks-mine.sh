brk() { f=crates/shruti-core/src/$1; cp $f /tmp/keep; sed -i "$2" $f; echo "== $3: changed lines: $(diff /tmp/keep $f | grep -c '^>')"; cargo test -p shruti-core --test $3 2>&1 | grep -E 'FAILED|test result' | head -12; cp /tmp/keep $f; }
brk placement/validate.rs 's/if !seen.placed.insert(key) {/if !seen.placed.insert(key) \&\& false {/' every_word_accounted
brk placement/validate.rs 's/text: Spoken::new(text),/text: Spoken::new(text.replace("left", "right")),/' no_word_of_its_own
brk placement/items.rs 's/\.filter(|item| item.owner == Owner::Engine)/.filter(|_| true)/' users_text
brk dictation/advance.rs 's/is_some_and(|r| r.is_fallback())/is_some_and(|r| !r.is_fallback())/' doubt_is_shown
brk base/spoken.rs 's/write!(formatter, "Spoken({} chars)", self.char_count())/write!(formatter, "Spoken({})", self.0)/' leaves_nothing_behind
cargo clippy -p shruti-core --tests -- -D warnings 2>&1 | tail -3
