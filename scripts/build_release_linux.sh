#!/usr/bin/env bash
# Build a self-contained WordBytes Linux x86_64 release folder and tarball.
#
# Produces dist/WordBytes-v<Version>-linux-x86_64/ and .tar.gz containing:
#   - wordbytes (release build)
#   - data/wordbytes.seed.db (vocabulary kept, statuses reset, user data cleared)
#   - lemmatizer/python/ (relocatable CPython + spaCy + German model, default MD)
#   - README.txt, LICENSE and THIRD_PARTY_NOTICES.txt
#
# The lemmatizer runtime is cached in .release-cache/, so repeated builds do
# not re-download Python/spaCy. Run this script on x86_64 Linux (CI uses
# Ubuntu 22.04 so the binary stays compatible with glibc 2.35+ distributions).
set -euo pipefail

Version=""
SourceDb="data/wordbytes.db"
SpacyModel="de_core_news_md"
SpacyVersion="3.8.18"
ModelVersion="3.8.0"
PythonVersion="3.12.16"
PbsRelease="20261215"
PythonSha256="bcf13b51a5db1de95ae4e72498c0d46f14dd79a7fee55b58cb7f4166687b9093"
OutputDir="dist"
SkipTests=0
SkipBuild=0
SkipLemmatizer=0
RefreshLemmatizer=0
SkipTar=0
AllowEmptySeed=0

usage() {
    cat <<'EOF'
Usage: scripts/build_release_linux.sh [options]

Options:
  --version VERSION       Release label (default: version from Cargo.toml)
  --source-db PATH        Existing WordBytes DB used for the seed vocabulary
                          (default: data/wordbytes.db)
  --spacy-model NAME      German spaCy model to bundle (default: de_core_news_md)
  --skip-tests            Skip cargo test before building
  --skip-build            Reuse target/release/wordbytes if it already exists
  --skip-lemmatizer       Do not bundle Python/spaCy (testing only)
  --refresh-lemmatizer    Rebuild the cached lemmatizer runtime
  --allow-empty-seed      Allow a package without starter vocabulary. If the
                          source DB is missing, a fresh empty DB is created.
  --output-dir DIR        Output directory (default: dist)
  --skip-tar              Stop after creating the release folder
  -h, --help              Show this help

The script expects to run from the repository root (relative paths are resolved
against the current directory). Requires Rust/Cargo, curl, tar and internet
access on the first build (or a warmed .release-cache).
EOF
}

while [ "$#" -gt 0 ]; do
    case "$1" in
        --version)
            Version="${2:?--version requires a value}"
            shift 2
            ;;
        --source-db)
            SourceDb="${2:?--source-db requires a value}"
            shift 2
            ;;
        --spacy-model)
            SpacyModel="${2:?--spacy-model requires a value}"
            shift 2
            ;;
        --output-dir)
            OutputDir="${2:?--output-dir requires a value}"
            shift 2
            ;;
        --skip-tests)
            SkipTests=1
            shift
            ;;
        --skip-build)
            SkipBuild=1
            shift
            ;;
        --skip-lemmatizer)
            SkipLemmatizer=1
            shift
            ;;
        --refresh-lemmatizer)
            RefreshLemmatizer=1
            shift
            ;;
        --allow-empty-seed)
            AllowEmptySeed=1
            shift
            ;;
        --skip-tar)
            SkipTar=1
            shift
            ;;
        -h|--help)
            usage
            exit 0
            ;;
        *)
            echo "error: unknown argument: $1" >&2
            usage >&2
            exit 2
            ;;
    esac
done

if [ "$(uname -s)" != "Linux" ]; then
    echo "error: build_release_linux.sh must run on Linux (found $(uname -s))." >&2
    exit 1
fi
if [ "$(uname -m)" != "x86_64" ]; then
    echo "error: this script builds the x86_64 bundle (found $(uname -m))." >&2
    exit 1
fi
if [ -z "$SpacyModel" ]; then
    echo "error: --spacy-model must not be empty." >&2
    exit 1
fi

for tool in curl tar sha256sum; do
    if ! command -v "$tool" >/dev/null 2>&1; then
        echo "error: required tool not found: $tool" >&2
        exit 1
    fi
done

script_dir="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
repo_root="$(cd "$script_dir/.." && pwd)"
cd "$repo_root"

if [ -z "$Version" ]; then
    Version="$(
        sed -n 's/^[[:space:]]*version[[:space:]]*=[[:space:]]*"\([^"]*\)".*/\1/p' Cargo.toml \
            | head -n 1
    )"
fi
if [ -z "$Version" ]; then
    echo "error: could not read version from Cargo.toml." >&2
    exit 1
fi

release_name="WordBytes-v${Version}-linux-x86_64"
output_root="$OutputDir"
stage="$output_root/$release_name"
tarball="$output_root/$release_name.tar.gz"
cache_root="$repo_root/.release-cache"
mkdir -p "$output_root" "$cache_root"
rm -rf "$stage"
rm -f "$tarball" "$tarball.sha256"
mkdir -p "$stage/data"

working_root="$(mktemp -d "${TMPDIR:-/tmp}/wordbytes-linux-build.XXXXXX")"
cleanup() {
    rm -rf "$working_root"
}
trap cleanup EXIT

# 1. Release binary.
if [ "$SkipBuild" -eq 0 ]; then
    if ! command -v cargo >/dev/null 2>&1; then
        echo "error: cargo is required unless --skip-build is used." >&2
        exit 1
    fi
    if [ "$SkipTests" -eq 0 ]; then
        echo "==> Running test suite (cargo test --locked)"
        cargo test --locked
    fi
    echo "==> Building release binary (cargo build --release --locked)"
    cargo build --release --locked
fi
built_binary="$repo_root/target/release/wordbytes"
if [ ! -x "$built_binary" ]; then
    echo "error: release binary not found at $built_binary (run without --skip-build first)." >&2
    exit 1
fi
cp "$built_binary" "$stage/wordbytes"
chmod +x "$stage/wordbytes"

# 2. Bundled lemmatizer runtime (relocatable CPython + spaCy + model), cached.
cache_key="lemmatizer-py${PythonVersion}-pbs${PbsRelease}-${SpacyModel}-${ModelVersion}-spacy${SpacyVersion}-linux-x86_64"
lemma_cache="$cache_root/$cache_key"
bundled_python="$lemma_cache/python/bin/python3"
if [ "$SkipLemmatizer" -eq 1 ]; then
    echo "==> Skipping lemmatizer bundle (--skip-lemmatizer)"
else
    if [ "$RefreshLemmatizer" -eq 1 ] || [ ! -x "$bundled_python" ]; then
        echo "==> Building bundled lemmatizer ($SpacyModel, spaCy $SpacyVersion, Python $PythonVersion)"
        rm -rf "$lemma_cache" "$lemma_cache.building"
        working="$lemma_cache.building"
        mkdir -p "$working"

        archive_name="cpython-${PythonVersion}+${PbsRelease}-x86_64-unknown-linux-gnu-install_only.tar.gz"
        archive="$cache_root/$archive_name"
        if [ ! -f "$archive" ]; then
            url="https://github.com/astral-sh/python-build-standalone/releases/download/${PbsRelease}/cpython-${PythonVersion}%2B${PbsRelease}-x86_64-unknown-linux-gnu-install_only.tar.gz"
            echo "    downloading $url"
            curl -fL --retry 3 --retry-delay 2 "$url" -o "$archive.part"
            mv "$archive.part" "$archive"
        fi
        echo "$PythonSha256  $archive" | sha256sum -c -

        tar -xzf "$archive" -C "$working"
        py="$working/python/bin/python3"
        if [ ! -x "$py" ]; then
            echo "error: extracted Python runtime is missing python/bin/python3." >&2
            exit 1
        fi
        if ! "$py" -m pip --version >/dev/null 2>&1; then
            echo "    bootstrapping pip in bundled Python"
            curl -fsSL https://bootstrap.pypa.io/get-pip.py -o "$working/get-pip.py"
            "$py" "$working/get-pip.py" --no-warn-script-location --disable-pip-version-check
            rm -f "$working/get-pip.py"
        fi

        model_wheel_url="https://github.com/explosion/spacy-models/releases/download/${SpacyModel}-${ModelVersion}/${SpacyModel}-${ModelVersion}-py3-none-any.whl"
        "$py" -m pip install --no-cache-dir --disable-pip-version-check --no-warn-script-location \
            --only-binary=:all: "spacy==${SpacyVersion}" "$model_wheel_url"
        "$py" -c "import importlib.util, sys, spacy; assert importlib.util.find_spec(sys.argv[1]), 'model missing'; nlp = spacy.load(sys.argv[1]); print('spaCy', spacy.__version__, 'model', nlp.meta['name'], nlp.meta['version'])" "$SpacyModel"

        find "$working/python" -type d -name "__pycache__" -prune -exec rm -rf {} +
        cat > "$working/THIRD_PARTY_NOTICES.txt" <<EOF
WordBytes bundled lemmatizer runtime
Python $PythonVersion (python-build-standalone $PbsRelease; PSF License; see python/LICENSE.txt if included)
spaCy $SpacyVersion (MIT)
$SpacyModel $ModelVersion (MIT)
Other wheels installed in python/lib/site-packages retain their own licenses;
see the *.dist-info directories for full metadata.
EOF
        mv "$working" "$lemma_cache"
    else
        echo "==> Reusing cached lemmatizer runtime: $lemma_cache"
    fi
    cp -a "$lemma_cache" "$stage/lemmatizer"
fi

# 3. Clean seed database.
seed_python="$stage/lemmatizer/python/bin/python3"
if [ ! -x "$seed_python" ]; then
    seed_python="$(command -v python3 || true)"
fi
if [ -z "$seed_python" ]; then
    echo "error: Python 3 is required to build the seed database." >&2
    exit 1
fi

allow_empty_arg=0
if [ "$AllowEmptySeed" -eq 1 ]; then
    allow_empty_arg=1
fi

source_db=""
if [ -n "$SourceDb" ] && [ -f "$SourceDb" ]; then
    source_db="$SourceDb"
elif [ "$AllowEmptySeed" -eq 1 ]; then
    echo "==> Creating a fresh empty source database"
    source_db="$working_root/empty-source.db"
    "$stage/wordbytes" --no-open --port 0 --db "$source_db" > "$working_root/init.log" 2>&1 &
    init_pid=$!
    ready=0
    for _ in $(seq 1 150); do
        if grep -q "database ready" "$working_root/init.log" 2>/dev/null; then
            ready=1
            break
        fi
        if ! kill -0 "$init_pid" 2>/dev/null; then
            break
        fi
        sleep 0.1
    done
    kill "$init_pid" 2>/dev/null || true
    wait "$init_pid" 2>/dev/null || true
    if [ "$ready" -ne 1 ] || [ ! -f "$source_db" ]; then
        echo "error: could not initialize an empty database." >&2
        cat "$working_root/init.log" >&2 || true
        exit 1
    fi
else
    echo "error: source database not found: $SourceDb" >&2
    echo "Pass --source-db PATH, or --allow-empty-seed to build without starter vocabulary." >&2
    exit 1
fi

echo "==> Building clean seed database"
if [ "$allow_empty_arg" -eq 1 ]; then
    "$seed_python" "$repo_root/scripts/build_seed_db.py" \
        --source "$source_db" \
        --out "$stage/data/wordbytes.seed.db" \
        --allow-empty
else
    "$seed_python" "$repo_root/scripts/build_seed_db.py" \
        --source "$source_db" \
        --out "$stage/data/wordbytes.seed.db"
fi

# 4. Release notes / notices.
release_readme="$repo_root/docs/RELEASE_README_LINUX.txt"
if [ ! -f "$release_readme" ]; then
    echo "error: end-user Linux README not found: $release_readme" >&2
    exit 1
fi
cp "$release_readme" "$stage/README.txt"
if [ -f "$repo_root/LICENSE" ]; then
    cp "$repo_root/LICENSE" "$stage/LICENSE"
fi

# 5. Tarball and checksum.
rm -rf "$stage/data/tmp"
if [ "$SkipTar" -eq 0 ]; then
    echo "==> Creating $tarball"
    tar -czf "$tarball" -C "$output_root" "$release_name"
    hash="$(sha256sum "$tarball" | awk '{print $1}')"
    printf '%s  %s\n' "$hash" "$(basename "$tarball")" > "$tarball.sha256"
    size="$(du -h "$tarball" | awk '{print $1}')"
    echo ""
    echo "Release ready:"
    echo "  Folder: $stage"
    echo "  Tar:    $tarball ($size)"
    echo "  SHA256: $hash"
else
    echo ""
    echo "Release folder ready: $stage (--skip-tar)"
fi
