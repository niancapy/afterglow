; Tauri runs CheckIfAppIsRunning on the installed executable after PREINSTALL.
; Give the updating host time to return its IPC response and exit voluntarily.
!macro NSIS_HOOK_PREINSTALL
  ${If} $UpdateMode = 1
    Sleep 300
  ${EndIf}
!macroend

; /UPDATE /P /R relaunches via .onInstSuccess. Interactive installs use
; the finish page's Run checkbox. This process only initializes settings.
!macro NSIS_HOOK_POSTINSTALL
  ClearErrors
  ExecWait '"$INSTDIR\${MAINBINARYNAME}.exe" --initialize-settings' $0
  ${If} ${Errors}
  ${OrIf} $0 != 0
    Abort "Unable to initialize Afterglow settings in your Documents folder."
  ${EndIf}
!macroend
