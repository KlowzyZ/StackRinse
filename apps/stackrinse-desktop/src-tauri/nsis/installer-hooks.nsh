!macro NSIS_HOOK_PREINSTALL
  ; The NSIS stub strips its recognized /D= suffix from $CMDLINE and can replace
  ; an invalid override with its default. Refuse that substitution in silent installs.
  IfSilent 0 stackrinse_install_check_current

  Push $0
  Push $1
  Push $2
  System::Call 'kernel32::GetCommandLineW() p .r0'
  System::Call 'kernel32::lstrlenW(p r0) i .r1'
  IntCmp $1 ${NSIS_MAX_STRLEN} stackrinse_install_invalid_override 0 stackrinse_install_invalid_override
  System::Call 'kernel32::lstrcpynW(w .r1, p r0, i ${NSIS_MAX_STRLEN})'

  StrLen $2 $CMDLINE
  StrCpy $0 $1 $2
  StrCmpS $0 $CMDLINE 0 stackrinse_install_invalid_override
  StrCpy $1 $1 "" $2
  StrCmpS $1 "" stackrinse_install_override_valid
  StrCpy $2 $1 4
  StrCmpS $2 " /D=" 0 stackrinse_install_invalid_override
  StrCpy $1 $1 "" 4
  StrCmpS $1 "" stackrinse_install_invalid_override
  ClearErrors
  GetFullPathName $1 $1
  IfErrors stackrinse_install_invalid_override 0
  GetFullPathName $2 "$INSTDIR"
  IfErrors stackrinse_install_invalid_override 0
  StrCmpS $1 $2 stackrinse_install_override_valid stackrinse_install_invalid_override

  stackrinse_install_override_valid:
    Pop $2
    Pop $1
    Pop $0
    Goto stackrinse_install_check_current
  stackrinse_install_invalid_override:
    Pop $2
    Pop $1
    Pop $0
    Goto stackrinse_install_directory_refused

  stackrinse_install_check_current:
    ClearErrors
    SetOutPath "$INSTDIR"
    IfErrors 0 stackrinse_install_directory_ready
  stackrinse_install_directory_refused:
    MessageBox MB_OK|MB_ICONSTOP "StackRinse could not use the selected installation folder." /SD IDOK
    SetErrorLevel 1
    Abort
  stackrinse_install_directory_ready:
!macroend
