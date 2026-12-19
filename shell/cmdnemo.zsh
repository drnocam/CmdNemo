# CmdNemo: çalıştırılan komutu ve klasörü uygulamaya bildirir.
typeset -g _cmdnemo_pipe=$CMDNEMO_PIPE
unset CMDNEMO_PIPE CMDNEMO_DIR
_cmdnemo_send() { [[ -p $_cmdnemo_pipe ]] && printf '%s\037%s\0' "$1" "$2" > $_cmdnemo_pipe }
_cmdnemo_preexec() { _cmdnemo_send C "$1" }
_cmdnemo_precmd() { _cmdnemo_send D "$?"$'\037'"$PWD" }
preexec_functions+=(_cmdnemo_preexec)
precmd_functions=(_cmdnemo_precmd $precmd_functions)
