#!/usr/bin/env bash
target=/build

build() {
  # rulebook-expect sharp/require-local-loop-variables
  for target in a b; do
    echo "$target"
  done
}

kept() {
  local candidate
  for candidate in a b; do
    echo "$candidate"
  done
}

outer() {
  local word
  inner() {
    for word in a b; do
      echo "$word"
    done
  }
  inner
}

for top in a b; do
  echo "$top"
done

waits() {
  for _ in 1 2 3; do
    echo waiting
  done
}

sorted() {
  local weight
  while read -r weight; do
    echo "$weight"
  done < <(for each in 3 1 2; do echo "$each"; done | sort)
  echo "$(for line in a b; do echo "$line"; done)"
}
