# Модули yami живут в своих репозиториях; какая версия подходит этой версии шелла — в modules.lock
# («repo tag» по строке). Здесь: где взять исходники модуля и как проверить подпись тега.
# YAMI_MODULES_DIR — папка с уже готовыми checkout'ами (разработка, сборка без сети).
# shellcheck shell=bash

YAMI_MODULES_URL="${YAMI_MODULES_URL:-https://github.com/Trendorin}"

# компонент → репозиторий; без репозитория — пакеты системы, а не наш модуль
m_repo() {
  case $1 in
    files) echo yami-files ;;
    view) echo yami-view ;;
    play) echo yami-play ;;
    shot) echo yami-shot ;;
    connect) echo yami-connect ;;
    login) echo yami-greet ;;
    fork) echo yami-niri ;;
    *) return 1 ;;
  esac
}
m_tag() { awk -v r="$1" '$1 == r { print $2 }' "$ROOT/modules.lock" 2>/dev/null; }

# папка исходников, записанная шагом «исходники» (do_fetch_module)
m_src() { [[ -s $CACHE/src-$1 ]] && cat "$CACHE/src-$1"; }
do_fetch_module() {
  local dir
  dir="$(m_fetch "$1")" || return 1
  printf '%s\n' "$dir" >"$CACHE/src-$1"
}
# выбранные модули: одной строкой на экране; дальше root-шаги и сборка берут всё из готовых папок
fetch_list() {
  local id repo
  for id in files view play shot connect login fork; do
    wants "$id" || continue
    repo="$(m_repo "$id")" && printf '%s\n' "$repo"
  done
}
do_fetch_modules() {
  local repo repos=() pids=() logs=() i bad=0
  ((PREBUILT)) && { prebuilt_fetch || return 1; }
  while IFS= read -r repo; do
    [[ -n $repo ]] && repos+=("$repo")
  done < <(fetch_list)
  # prebuilt: local unpack/copy is instant; git checkouts run in parallel over the network
  if ((PREBUILT || ${#repos[@]} <= 1)); then
    for repo in "${repos[@]}"; do
      echo "$repo"
      if ((PREBUILT)) && [[ -d $PREBUILT_DIR/modules/$repo ]]; then
        prebuilt_module "$repo" || return 1
      else
        do_fetch_module "$repo" || return 1
      fi
    done
    return 0
  fi
  for repo in "${repos[@]}"; do
    echo "$repo"
    local log="$CACHE/fetch-$repo.log"
    logs+=("$log")
    do_fetch_module "$repo" >"$log" 2>&1 &
    pids+=($!)
  done
  for i in "${!pids[@]}"; do
    if ! wait "${pids[$i]}"; then
      cat "${logs[$i]}" >&2
      bad=1
    fi
    rm -f -- "${logs[$i]}"
  done
  return "$bad"
}
plan_fetch() {
  if ((PREBUILT)); then
    add "$(t "готовые бинари: скачать и проверить подпись" "ready binaries: download and check the signature" "binários prontos: baixar e verificar a assinatura")" do_fetch_modules
  elif [[ -n "$(fetch_list)" ]]; then
    add "$(t "исходники модулей" "module sources" "código-fonte dos módulos")" do_fetch_modules
  fi
  return 0
}

# исходники модуля: печатает папку; нет сети или подписи — код возврата не 0
m_fetch() {
  local repo=$1 tag dir
  if [[ -n ${YAMI_MODULES_DIR:-} && -d $YAMI_MODULES_DIR/$repo ]]; then
    printf '%s\n' "$YAMI_MODULES_DIR/$repo"
    return 0
  fi
  tag="$(m_tag "$repo")"
  [[ -n $tag ]] || { echo "modules.lock: no version for $repo" >&2; return 1; }
  dir="${XDG_DATA_HOME:-$HOME/.local/share}/yami/modules/$repo"
  if [[ -d $dir/.git ]]; then
    GIT_TERMINAL_PROMPT=0 git -C "$dir" fetch --quiet --tags origin >&2 || {
      echo "$repo: repository not found or unreachable ($YAMI_MODULES_URL/$repo.git)" >&2
      return 1
    }
  else
    # the folder may hold the module's files from the ready binaries (prebuilt_module), not a checkout:
    # the clone goes next to it and takes its place only when it is complete
    mkdir -p "${dir%/*}"
    rm -rf -- "$dir.new"
    GIT_TERMINAL_PROMPT=0 git clone --quiet --no-checkout --filter=blob:none "$YAMI_MODULES_URL/$repo.git" "$dir.new" >&2 || {
      rm -rf -- "$dir.new"
      echo "$repo: repository not found or unreachable ($YAMI_MODULES_URL/$repo.git)" >&2
      return 1
    }
    rm -rf -- "$dir" && mv -- "$dir.new" "$dir" || return 1
  fi
  # тег — только по полному имени, а дальше по номерам объектов: голое имя «v3.0.0» подходит и ветке
  # (свежий клон получает ветку по умолчанию с сервера как свою), а `git checkout ИМЯ` берёт ветку
  # раньше тега — подпись тега сошлась бы, а собрался бы чужой код из одноимённой ветки
  local obj commit out
  if ! obj="$(git -C "$dir" rev-parse -q --verify "refs/tags/$tag")" || ! commit="$(git -C "$dir" rev-parse -q --verify "$obj^{commit}")"; then
    echo "$repo $tag: no such version in its repository" >&2
    return 1
  fi
  # подпись проверяется ключами из этой копии шелла: подмена модуля не пройдёт вместе с ним. Засчитывается
  # только подпись ключом из списка («for ИМЯ»): как в обновлениях шелла (update.rs, verify)
  if ! out="$(LC_ALL=C git -C "$dir" -c gpg.format=ssh -c "gpg.ssh.allowedSignersFile=$ROOT/keys/allowed_signers" -c gpg.minTrustLevel=fully verify-tag "$obj" 2>&1)" ||
    [[ $out != *'Good "git" signature for '* || $out == *'No principal matched'* ]]; then
    echo "$repo $tag: the signature does not check out" >&2
    return 1
  fi
  # Сборка и root-этап greetd используют только файлы проверенного коммита.
  git -C "$dir" -c core.hooksPath=/dev/null -c advice.detachedHead=false checkout --quiet --detach "$commit" >&2 || return 1
  local dirty
  dirty="$(git -C "$dir" status --porcelain=v1 --ignored --untracked-files=normal)" || return 1
  if [[ -n $dirty ]]; then
    echo "$repo: local files differ from the signed release ($dir)" >&2
    return 1
  fi
  printf '%s\n' "$dir"
}
