; What the installer does besides copying files.
;
; 1. The node (bhram.exe), or bhram-route.exe for Tor and Nym, runs beside the window and ends when the window's
;    program does. Its file can only be replaced once it is gone, so wait.
; 2. Removing BHRAM never removes the wallet, nor the first block, the keys
;    and the votes of a node: the first computer of a network may hold the only
;    copy of it. Only what can be fetched again is deleted, by name, only if
;    the person ticked the box, and nothing at all on a validator.

!macro BHRAM_WAIT FILE
  StrCpy $R8 0
  ${Do}
    ${IfNot} ${FileExists} "$INSTDIR\${FILE}"
      ${ExitDo}
    ${EndIf}
    ClearErrors
    FileOpen $R9 "$INSTDIR\${FILE}" a
    ${IfNot} ${Errors}
      FileClose $R9
      ${ExitDo}
    ${EndIf}
    IntOp $R8 $R8 + 1
    Sleep 250
  ${LoopUntil} $R8 > 80
!macroend

!macro BHRAM_STOP
  !insertmacro CheckIfAppIsRunning "$INSTDIR\bhram-desktop.exe" "${PRODUCTNAME}"
  !insertmacro BHRAM_WAIT "bhram.exe"
  !insertmacro BHRAM_WAIT "bhram-route.exe"
  ClearErrors
!macroend

!macro NSIS_HOOK_PREINSTALL
  !insertmacro BHRAM_STOP
!macroend

!macro NSIS_HOOK_PREUNINSTALL
  !insertmacro BHRAM_STOP
  ${If} $DeleteAppDataCheckboxState = 1
  ${AndIf} $UpdateMode <> 1
    SetShellVarContext current
    ${IfNot} ${FileExists} "$LOCALAPPDATA\${BUNDLEID}\node\votes-for"
      RmDir /r "$LOCALAPPDATA\${BUNDLEID}\node\blocks"
    ${EndIf}
    RmDir /r "$LOCALAPPDATA\${BUNDLEID}\EBWebView"
    RmDir /r "$APPDATA\${BUNDLEID}"
    Delete "$LOCALAPPDATA\${BUNDLEID}\lock"
    ; Only if nothing is left, so never with a wallet in it.
    RmDir "$LOCALAPPDATA\${BUNDLEID}"
  ${EndIf}
  ; Keeps the installer's own step from deleting the whole folder.
  StrCpy $DeleteAppDataCheckboxState 0
!macroend
