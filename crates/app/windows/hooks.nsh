; What the uninstaller of the app does beyond what Tauri's template does. See
; https://v2.tauri.app/distribute/windows-installer/#installer-hooks
;
; Nothing is done when the app stays: in an update ($UpdateMode), and when the setup program runs the old
; uninstaller before it installs. The setup program runs it in the install folder itself, with `_?=`, while
; an uninstaller that a person or Windows starts copies itself to a temporary folder first.

!macro NSIS_HOOK_PREUNINSTALL
  ${If} $UpdateMode <> 1
  ${AndIf} $EXEDIR != $INSTDIR
    ; Programs that agents started would keep their files. The template asks about them only after this hook,
    ; and a person who says no there must stay connected.
    !insertmacro CheckIfAppIsRunning "$INSTDIR\${MAINBINARYNAME}.exe" "${PRODUCTNAME}"
    ; While the program is still there, it takes itself out of the settings of the agents.
    ExecWait '"$INSTDIR\${MAINBINARYNAME}.exe" disconnect --all'
  ${EndIf}
!macroend

!macro NSIS_HOOK_POSTUNINSTALL
  ${If} $UpdateMode <> 1
  ${AndIf} $EXEDIR != $INSTDIR
    ; The cache of the web view and converted models. Every character has its own copy of its model.
    ; The list of characters in $APPDATA stays unless the person asked for app data to be deleted.
    SetShellVarContext current
    RMDir /r "$LOCALAPPDATA\${BUNDLEID}"
    ; Where the installer noted the install folder.
    DeleteRegKey SHCTX "${MANUPRODUCTKEY}"
    DeleteRegKey /ifempty SHCTX "${MANUKEY}"
  ${EndIf}
!macroend
