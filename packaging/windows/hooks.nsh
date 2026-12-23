; What the installer does besides copying files.
;
; 0. The folder, the shortcuts and the entries in the registry are called
;    "BHRAM Chronofold": Windows does not tell BHRAM from Bhram, and another
;    program may have that name. A folder with something in it that is not
;    ours is refused. The uninstaller deletes its own files by name and the
;    folder only when it is empty (Tauri's part does so too).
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

; Ours: the app is there, or this installer was here before (an update may
; have taken the app away just now) and no program of that name came since.
!macro BHRAM_OUR_FOLDER
  ReadRegStr $R7 SHCTX "${MANUPRODUCTKEY}" ""
  ${If} ${FileExists} "$INSTDIR\bhram-desktop.exe"
    StrCpy $R7 "ours"
  ${ElseIf} $R7 == $INSTDIR
  ${AndIfNot} ${FileExists} "$INSTDIR\uninstall.exe"
  ${AndIfNot} ${FileExists} "$INSTDIR\bhram.exe"
    StrCpy $R7 "ours"
  ${Else}
    StrCpy $R7 "empty"
    FindFirst $R8 $R9 "$INSTDIR\*.*"
    ${DoWhile} $R9 != ""
      ${If} $R9 != "."
      ${AndIf} $R9 != ".."
        StrCpy $R7 "strange"
      ${EndIf}
      FindNext $R8 $R9
    ${Loop}
    FindClose $R8
  ${EndIf}
  ClearErrors
  ${If} $R7 == "strange"
    MessageBox MB_OK|MB_ICONSTOP "The folder $INSTDIR already holds files of another program. Nothing was installed or changed. Start again and choose another folder." /SD IDOK
    SetErrorLevel 2
    Quit
  ${EndIf}
!macroend

!macro NSIS_HOOK_PREINSTALL
  !insertmacro BHRAM_OUR_FOLDER
  !insertmacro BHRAM_STOP
!macroend

; What the list of apps shows.
!macro NSIS_HOOK_POSTINSTALL
  WriteRegStr SHCTX "${UNINSTKEY}" "DisplayName" "BHRAM (wallet and node)"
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
    Delete "$LOCALAPPDATA\${BUNDLEID}\lock"
    ; Only if nothing is left, so never with a wallet in it.
    RmDir "$LOCALAPPDATA\${BUNDLEID}"
  ${EndIf}
  ; Keeps the installer's own step from deleting the whole folder.
  StrCpy $DeleteAppDataCheckboxState 0
!macroend

; Somebody else's files kept the folder alive. Remember that it was ours, or
; the next installation (an update may remove first) would refuse it.
!macro NSIS_HOOK_POSTUNINSTALL
  ${If} ${FileExists} "$INSTDIR\*.*"
    WriteRegStr SHCTX "${MANUPRODUCTKEY}" "" $INSTDIR
  ${EndIf}
!macroend
