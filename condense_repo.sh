#!/usr/bin/env bash
set -euo pipefail

# Dossier où se trouve ce script (et non le pwd du terminal)
SCRIPT_DIR="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd)"
SCRIPT_NAME="$(basename -- "${BASH_SOURCE[0]}")"
SCRIPT_PATH="$SCRIPT_DIR/$SCRIPT_NAME"

# Fichier de sortie (modifiable en 1er argument : ./condense_repo.sh sortie.txt)
OUT_FILE="${1:-$SCRIPT_DIR/repo_dump.txt}"
OUT_ABS="$(realpath -m -- "$OUT_FILE" 2>/dev/null || printf '%s' "$OUT_FILE")"

# Dossiers ignorés (conserve .cargo, .github, scripts, src, etc.)
IGNORE_DIRS=(
    ".git" "target" "_condensed" "node_modules" "__pycache__" ".venv" "venv"
)

# Motifs de fichiers ignorés (retire Cargo.lock si tu veux aussi l'inclure)
IGNORE_FILES=(
    "Cargo.lock" "package-lock.json" "pnpm-lock.yaml" "yarn.lock"
    "*.exe" "*.dll" "*.so" "*.pdb" "*.rlib" "*.o" "*.obj" "*.a"
    "*.png" "*.jpg" "*.jpeg" "*.gif" "*.ico" "*.webp" "*.bmp"
    "*.zip" "*.7z" "*.tar" "*.gz" "*.xz" "*.pdf" "*.wasm"
)

# Limite par fichier en octets (0 = aucune limite)
MAX_FILE_BYTES=0

is_text_file() {
    local f="$1"
    if [[ ! -s "$f" ]]; then
        return 0
    fi
    if command -v file >/dev/null 2>&1; then
        local enc
        enc="$(file --brief --mime-encoding -- "$f" 2>/dev/null || printf 'binary')"
        [[ "$enc" != "binary" && "$enc" != utf-16* ]]
    else
        LC_ALL=C grep -Iq . -- "$f"
    fi
}

# Construction de l'expression -prune pour find
PRUNE_ARGS=()
for d in "${IGNORE_DIRS[@]}"; do
    PRUNE_ARGS+=(-name "$d" -o)
done
unset 'PRUNE_ARGS[${#PRUNE_ARGS[@]}-1]'

FILES=()
SIZES=()
SKIPPED=()
TOTAL_BYTES=0

while IFS= read -r -d '' file; do
    if [[ "$file" == "$SCRIPT_PATH" || "$file" == "$OUT_ABS" ]]; then
        continue
    fi

    rel="${file#"$SCRIPT_DIR"/}"
    base="$(basename -- "$file")"

    skip=0
    for pat in "${IGNORE_FILES[@]}"; do
        # shellcheck disable=SC2053
        if [[ "$base" == $pat ]]; then
            SKIPPED+=("motif ignoré : $rel")
            skip=1
            break
        fi
    done
    (( skip == 1 )) && continue

    if [[ ! -r "$file" ]]; then
        SKIPPED+=("illisible : $rel")
        continue
    fi

    size="$(wc -c < "$file" | tr -d ' ')"
    if (( MAX_FILE_BYTES > 0 && size > MAX_FILE_BYTES )); then
        SKIPPED+=("trop volumineux (${size} o) : $rel")
        continue
    fi

    if ! is_text_file "$file"; then
        SKIPPED+=("binaire : $rel")
        continue
    fi

    FILES+=("$file")
    SIZES+=("$size")
    TOTAL_BYTES=$((TOTAL_BYTES + size))
done < <(find "$SCRIPT_DIR" -mindepth 1 \( -type d \( "${PRUNE_ARGS[@]}" \) -prune \) -o -type f -print0 | LC_ALL=C sort -z)

mkdir -p -- "$(dirname -- "$OUT_ABS")"

{
    printf '=== DUMP DU DÉPÔT : %s ===\n' "$(basename -- "$SCRIPT_DIR")"
    printf 'Total fichiers inclus : %d\n' "${#FILES[@]}"
    printf 'Total fichiers ignorés : %d\n' "${#SKIPPED[@]}"
    printf 'Taille source cumulée : %d o\n\n' "$TOTAL_BYTES"
    printf '%s\n' "----------------------------------------------------------------------"

    for ((i = 0; i < ${#FILES[@]}; i++)); do
        rel="${FILES[i]#"$SCRIPT_DIR"/}"
        printf '[%7d o] %s\n' "${SIZES[i]}" "$rel"
    done

    if (( ${#SKIPPED[@]} > 0 )); then
        printf '\n--- Fichiers ignorés ---\n'
        for s in "${SKIPPED[@]}"; do
            printf '  - %s\n' "$s"
        done
    fi

    for ((i = 0; i < ${#FILES[@]}; i++)); do
        f="${FILES[i]}"
        rel="${f#"$SCRIPT_DIR"/}"
        printf '\n\n==================== FILE: %s (%d o) ====================\n' "$rel" "${SIZES[i]}"
        cat -- "$f"
        printf '\n'
    done
} > "$OUT_ABS"

OUT_BYTES="$(wc -c < "$OUT_ABS" | tr -d ' ')"
OUT_KB="$(awk -v b="$OUT_BYTES" 'BEGIN { printf "%.1f", b / 1024 }')"

echo "Terminé : $OUT_ABS"
echo "Fichiers inclus : ${#FILES[@]} (ignorés : ${#SKIPPED[@]})"
echo "Taille du dump : ${OUT_KB} Ko (${OUT_BYTES} octets)"
