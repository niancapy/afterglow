!macro NSIS_HOOK_POSTINSTALL
  ClearErrors
  ExecWait '"$INSTDIR\${MAINBINARYNAME}.exe" --initialize-settings' $0
  ${If} ${Errors}
  ${OrIf} $0 != 0
    Abort "Unable to initialize Afterglow settings in your Documents folder."
  ${EndIf}
!macroend
