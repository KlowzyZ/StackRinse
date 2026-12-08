!macro NSIS_HOOK_PREINSTALL
  ; Tauri's section sets the output path and then continues even when it fails.
  ; Check the path with a fresh error flag before files and shortcuts are written.
  ClearErrors
  SetOutPath "$INSTDIR"
  IfErrors 0 stackrinse_install_directory_ready
    MessageBox MB_OK|MB_ICONSTOP "StackRinse could not use the selected installation folder." /SD IDOK
    SetErrorLevel 1
    Abort
  stackrinse_install_directory_ready:
!macroend
