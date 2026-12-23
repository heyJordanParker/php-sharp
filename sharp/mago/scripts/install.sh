#!/usr/bin/env bash

set -euo pipefail

REPO="heyJordanParker/php-sharp"
BIN_NAME="sharp"
INSTALL_ROOT="$HOME/.local/share/sharp"
STAGING=""
TMP_DIR=$(mktemp -d)
NEW_ISSUE="https://github.com/heyJordanParker/php-sharp/issues/new"
INSTALL_DIR=""
VERSION=""
VERIFY_MODE="auto"

function separator() {
    echo
    echo -e "\033[39m======================================================================\033[0m"
    echo
}

function cleanup() {
    rm -rf "$TMP_DIR";
    if [ -n "$STAGING" ]; then
      rm -rf "$STAGING"
    fi
}

trap cleanup EXIT

function red() { echo -e "\033[31m$1\033[0m"; }
function green() { echo -e "\033[32m$1\033[0m"; }
function yellow() { echo -e "\033[33m$1\033[0m"; }
function blue() { echo -e "\033[34m$1\033[0m"; }
function fail() {
  red "$1"
  exit 1
}

blue "Welcome to the PHP# Installer!"
blue "This script will download and install sharp for your system."
echo
yellow "If you encounter any issues, please open a GitHub issue at ${NEW_ISSUE}."

for arg in "$@"; do
  case $arg in
    --install-dir=*)
      INSTALL_DIR="${arg#*=}"
      ;;
    --version=*)
      VERSION="${arg#*=}"
      ;;
    --always-verify)
      if [ "$VERIFY_MODE" = "never" ]; then
        fail "Cannot combine --always-verify with --no-verify."
      fi
      VERIFY_MODE="always"
      ;;
    --no-verify)
      if [ "$VERIFY_MODE" = "always" ]; then
        fail "Cannot combine --always-verify with --no-verify."
      fi
      VERIFY_MODE="never"
      ;;
    *)
      fail "Unknown argument: $arg"
      ;;
  esac
done

sha256_tool() {
  if command -v sha256sum > /dev/null; then
    echo "sha256sum"
  elif command -v shasum > /dev/null; then
    echo "shasum -a 256"
  fi
}

case "$VERIFY_MODE" in
  never)
    separator
    yellow "Verification: OFF (--no-verify)."
    yellow "The downloaded archive will be installed without checking its checksum."
    ;;

  *)
    separator
    if [ -z "$(sha256_tool)" ]; then
      red "Neither 'sha256sum' nor 'shasum' is installed, so the download cannot be verified."
      red "Install one, or pass --no-verify."
      fail "Aborting: refusing to install without checksum verification."
    fi
    green "Checksum verification: ON. The archive must match the SHA-256 the release publishes."
    ;;
esac

separator

# Get the system's target triple
green "Detecting your system configuration..."
arch=$(uname -m)
os=$(uname -s | tr '[:upper:]' '[:lower:]')

# A release publishes sharp for macOS on Apple silicon and for glibc Linux on arm64 and x86_64, the platforms PHP# runs
# on. A Linux whose ldd names musl, such as Alpine, has no build, and one without ldd takes the glibc build.
case "$arch" in
  x86_64 | amd64)
    arch="x86_64"
    ;;
  arm64 | aarch64)
    arch="aarch64"
    ;;
  *)
    fail "No PHP# release has a binary for ${arch}: it builds for arm64 and x86_64."
    ;;
esac

case "$os" in
  darwin)
    if [ "$arch" != aarch64 ]; then
      fail "No PHP# release has a binary for Intel macOS: it builds for macOS on Apple silicon."
    fi
    target_triple="aarch64-apple-darwin"
    ;;
  linux)
    if command -v ldd > /dev/null && ldd --version 2>&1 | grep -q "musl"; then
      fail "No PHP# release has a binary for musl Linux, such as Alpine: it builds for glibc Linux."
    fi
    target_triple="${arch}-unknown-linux-gnu"
    ;;
  *)
    fail "No PHP# release has a binary for ${os}: it builds for macOS and Linux."
    ;;
esac

green "Detected target: ${target_triple}"

separator

# Determine installation directory
binary_dir=""
if [ -n "$INSTALL_DIR" ]; then
  binary_dir="$INSTALL_DIR"
  if [ ! -d "$binary_dir" ]; then
    fail "The provided installation directory does not exist: $binary_dir"
  elif [ ! -w "$binary_dir" ]; then
    fail "The provided installation directory is not writable: $binary_dir"
  fi
else
    possible_dirs=("/usr/local/bin" "/usr/bin" "/bin")
    for dir in "${possible_dirs[@]}"; do
      if [ ! -d "$dir" ]; then
        yellow "The directory $dir does not exist. Trying the next directory..."

        continue
      fi

      if [ ! -w "$dir" ]; then
        yellow "The directory $dir is not writable. Trying the next directory..."

        continue
      fi

      binary_dir="$dir"
      break
    done

    if [ -z "$binary_dir" ]; then
      yellow "No suitable installation directory found. Using the current directory instead."
      binary_dir=$(pwd)
      echo
    fi
fi

green "PHP# will be installed to: $INSTALL_ROOT"
green "The sharp command will be in: $binary_dir"

separator

# Determine which version to install
if [ -n "$VERSION" ]; then
  # Use the specified version
  latest_tag="$VERSION"
  green "Installing specified version: ${latest_tag}"
else
  # Fetch the latest release tag
  green "Fetching the latest release of PHP#..."
  if command -v curl > /dev/null; then
    response=$(curl -s -f "https://api.github.com/repos/${REPO}/releases/latest") || {
      red "Failed to fetch the latest release. Please check your internet connection or try again later."
      fail "Open an issue on GitHub at ${NEW_ISSUE} if the issue persists."
    }
  elif command -v wget > /dev/null; then
    response=$(wget -q -O - "https://api.github.com/repos/${REPO}/releases/latest") || {
      red "Failed to fetch the latest release. Please check your internet connection or try again later."
      fail "Open an issue on GitHub at ${NEW_ISSUE} if the issue persists."
    }
  else
    fail "Neither 'curl' nor 'wget' are installed. Please install one of these tools to proceed."
  fi

  latest_tag=$(echo "$response" | sed -n 's/.*"tag_name"[[:space:]]*:[[:space:]]*"\([^"]*\)".*/\1/p' | head -n 1)
  if [ -z "$latest_tag" ]; then
    red "Failed to extract the latest release tag from the GitHub API response."
    fail "Please open an issue on GitHub at ${NEW_ISSUE}."
  fi
  green "Latest release: ${latest_tag}"
fi

separator

# php-sharp tags a release as v<version>, and its assets carry the bare version
version="${latest_tag#v}"
file_name="${BIN_NAME}-${version}-${target_triple}"
# SHARP_ARCHIVE_URL names the archive to install in place of the release's, with its sums file beside it.
file_url="${SHARP_ARCHIVE_URL:-https://github.com/${REPO}/releases/download/v${version}/${file_name}.tar.gz}"
destination="${TMP_DIR}/${file_name}"

green "Downloading ${file_name}..."
if command -v curl > /dev/null; then
  curl_output=$(curl -fL "$file_url" -o "${destination}.tar.gz" 2>&1) || {
    if echo "$curl_output" | grep -q "404"; then
      red "The requested asset (${file_name}.tar.gz) does not exist."
      fail "Open an issue on GitHub at ${NEW_ISSUE} with the detected target: ${target_triple}."
    else
      red "Failed to download the archive. Please check your internet connection."
      fail "Try again later or open an issue on GitHub at ${NEW_ISSUE}."
    fi
  }
elif command -v wget > /dev/null; then
  wget -q --show-progress "$file_url" -O "${destination}.tar.gz" || {
    red "Failed to download the archive. Please check your internet connection."
    fail "Try again later or open an issue on GitHub at ${NEW_ISSUE}."
  }
else
  fail "Neither 'curl' nor 'wget' are installed. Please install one of these tools to proceed."
fi

green "Download complete!"

separator

# Keeps the unverified archive for inspection, names why it was refused, and exits.
function refuse() {
  quarantine="${PWD}/${file_name}.unverified.tar.gz"
  cp "${destination}.tar.gz" "$quarantine" || quarantine=""

  red "$1"
  red "Refusing to install."
  if [ -n "$quarantine" ]; then
    red "The archive has been preserved at:"
    red "  ${quarantine}"
    red "Inspect it manually; do not run anything from it."
  fi
  fail "Aborting installation."
}

if [ "$VERIFY_MODE" != "never" ]; then
  read -r -a sha256 <<< "$(sha256_tool)"

  sums_name="${BIN_NAME}-${version}-sha256sums.txt"
  sums_url="${file_url%/*}/${sums_name}"
  green "Verifying ${file_name}.tar.gz against ${sums_name}..."
  if command -v curl > /dev/null; then
    curl -fsSL "$sums_url" -o "${TMP_DIR}/${sums_name}" || fail "Release v${version} publishes no ${sums_name}, so the archive cannot be verified. Pass --no-verify to install it anyway."
  else
    wget -q "$sums_url" -O "${TMP_DIR}/${sums_name}" || fail "Release v${version} publishes no ${sums_name}, so the archive cannot be verified. Pass --no-verify to install it anyway."
  fi

  expected=$(awk -v name="${file_name}.tar.gz" '$2 == name { print $1 }' "${TMP_DIR}/${sums_name}")
  if [ -z "$expected" ]; then
    fail "${sums_name} holds no SHA-256 for ${file_name}.tar.gz, so the archive cannot be verified."
  fi

  actual=$("${sha256[@]}" "${destination}.tar.gz" | cut -d ' ' -f 1)
  if [ "$actual" != "$expected" ]; then
    refuse "CHECKSUM VERIFICATION FAILED for ${file_name}.tar.gz. Its SHA-256 is ${actual}, and ${sums_name} names ${expected}."
  fi

  green "Checksum verified: ${actual}"

  separator
fi

green "Extracting ${file_name}.tar.gz..."
# The archive unpacks beside the old install and then takes its place, so a failure leaves the old one working.
mkdir -p "${INSTALL_ROOT%/*}"
STAGING=$(mktemp -d "${INSTALL_ROOT}.XXXXXX")
mkdir "$STAGING/new"
if ! tar -xzf "${destination}.tar.gz" -C "$STAGING/new" --strip-components 1 || [ ! -x "$STAGING/new/bin/$BIN_NAME" ]; then
  red "Failed to extract ${file_name}.tar.gz."
  fail "Please open an issue on GitHub at ${NEW_ISSUE}."
fi
green "Extraction complete!"

separator

green "Installing to ${INSTALL_ROOT}..."
if [ -e "$INSTALL_ROOT" ]; then
  mv "$INSTALL_ROOT" "$STAGING/old"
fi
mv "$STAGING/new" "$INSTALL_ROOT"
if ln -sfn "$INSTALL_ROOT/bin/$BIN_NAME" "${binary_dir}/${BIN_NAME}"; then
  green "Installation complete!"

  if ! echo "$PATH" | grep -qE "(^|:)$binary_dir($|:)"; then
      echo
      yellow "> Note: The directory ${binary_dir} is not in your PATH."
      yellow "> This means you cannot run '${BIN_NAME}' directly from the terminal."
      echo
      yellow "To add ${binary_dir} to your PATH temporarily, run the following command:"
      echo   "  export PATH=${binary_dir}:\$PATH"
      echo
      yellow "To make this change permanent, add the following line to your shell configuration file (e.g., ~/.bashrc, ~/.zshrc, or ~/.profile):"
      echo   "  export PATH=${binary_dir}:\$PATH"
      echo
      yellow "Alternatively, you can link it from a directory already in your PATH, such as /usr/local/bin, by running:"
      echo "  sudo ln -s ${INSTALL_ROOT}/bin/${BIN_NAME} /usr/local/bin/${BIN_NAME}"
  fi
else
    red "Failed to link ${binary_dir}/${BIN_NAME}."
    fail "Please open an issue on GitHub at ${NEW_ISSUE}."
fi

exit 0
