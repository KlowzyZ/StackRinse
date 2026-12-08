!macro NSIS_HOOK_PREINSTALL
  ; Tauri's section sets the output path and then continues even when it fails.
  ; Also verify the requested directory exists before files and shortcuts are written.
  ClearErrors
  SetOutPath "$INSTDIR"
  IfErrors stackrinse_install_directory_refused 0

  Push $0
  Push $1
  StrCpy $1 "$INSTDIR"
  System::Call 'kernel32::GetFileAttributesW(w r1) i .r0'
  IntCmp $0 -1 stackrinse_install_directory_missing 0 0
  IntOp $0 $0 & 0x10 ; FILE_ATTRIBUTE_DIRECTORY
  IntCmp $0 0 stackrinse_install_directory_missing 0 0
  Pop $1
  Pop $0
  Goto stackrinse_install_directory_ready

  stackrinse_install_directory_missing:
    Pop $1
    Pop $0
  stackrinse_install_directory_refused:
    MessageBox MB_OK|MB_ICONSTOP "StackRinse could not use the selected installation folder." /SD IDOK
    SetErrorLevel 1
    Abort
  stackrinse_install_directory_ready:
!macroend
