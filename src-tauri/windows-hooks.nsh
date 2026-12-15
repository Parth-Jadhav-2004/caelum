!macro NSIS_HOOK_POSTINSTALL
  ; Upgrade only an existing login shortcut pointing to this installation.
  ${If} ${FileExists} "$SMSTARTUP\Caelum.lnk"
    !insertmacro IsShortcutTarget "$SMSTARTUP\Caelum.lnk" "$INSTDIR\${MAINBINARYNAME}.exe"
    Pop $0
    ${If} $0 == 1
      CreateShortcut "$SMSTARTUP\Caelum.lnk" "$INSTDIR\${MAINBINARYNAME}.exe" "--background"
    ${EndIf}
  ${EndIf}
!macroend
