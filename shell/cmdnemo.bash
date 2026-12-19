# CmdNemo: çalıştırılan komutu ve klasörü uygulamaya bildirir.
[ -r /etc/bash.bashrc ] && . /etc/bash.bashrc
[ -r ~/.bashrc ] && . ~/.bashrc
_cmdnemo_pipe=$CMDNEMO_PIPE
unset CMDNEMO_PIPE CMDNEMO_DIR
_cmdnemo_send() { [ -p "$_cmdnemo_pipe" ] && printf '%s\037%s\0' "$1" "$2" > "$_cmdnemo_pipe"; }
# PS0 komut okunduktan sonra, çalışmadan önce açılır. Geçmişe yazılmayan
# komutlarda (ör. HISTCONTROL=ignorespace) son satır değişmez, bildirilmez.
_cmdnemo_preexec() {
  local line HISTTIMEFORMAT=
  line=$(history 1)
  if [ "$line" != "$_cmdnemo_last" ]; then
    # Biçim: numara, değişiklik işareti (* ya da boşluk), boşluk, komut.
    [[ $line =~ ^[[:space:]]*[0-9]+[*\ ]\ (.*)$ ]] && _cmdnemo_send C "${BASH_REMATCH[1]}"
  fi
}
_cmdnemo_precmd() {
  local status=$? HISTTIMEFORMAT=
  _cmdnemo_last=$(history 1)
  _cmdnemo_send D "$status"$'\037'"$PWD"
  return $status
}
PS0='$(_cmdnemo_preexec)'$PS0
PROMPT_COMMAND=(_cmdnemo_precmd "${PROMPT_COMMAND[@]}")
