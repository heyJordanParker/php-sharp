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
