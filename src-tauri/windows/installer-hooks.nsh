; WinGlass / WinGloss -> Lucent. The product name is part of the install folder and of the uninstall key, so this
; installer does not see an install under a former name as its own. It removes it here (the app copies the user's
; data on first start, see storage::db::migrate_legacy_data) and recreates the shortcuts that uninstall takes away,
; which an /UPDATE install (the auto-updater) would otherwise skip.
Var LegacyStartMenuLnk
Var LegacyDesktopLnk

!macro RETIRE_LEGACY_INSTALL NAME
  ReadRegStr $R9 SHCTX "Software\Microsoft\Windows\CurrentVersion\Uninstall\${NAME}" "InstallLocation"
  StrCpy $R8 $R9 1
  ${If} $R8 == "$\""
    StrCpy $R9 $R9 -1 1
  ${EndIf}
  ${If} $R9 != ""
  ${AndIf} $R9 != $INSTDIR
  ${AndIf} ${FileExists} "$R9\uninstall.exe"
    ${If} ${FileExists} "$SMPROGRAMS\${NAME}.lnk"
      StrCpy $LegacyStartMenuLnk 1
    ${EndIf}
    ${If} ${FileExists} "$DESKTOP\${NAME}.lnk"
      StrCpy $LegacyDesktopLnk 1
    ${EndIf}
    ; Silent: closes the running old app, keeps its %APPDATA% folder, removes its shortcuts and Run entry.
    ExecWait '"$R9\uninstall.exe" /S _?=$R9'
    Delete "$R9\uninstall.exe"
    RMDir "$R9"
  ${EndIf}
!macroend

!macro NSIS_HOOK_PREINSTALL
  StrCpy $LegacyStartMenuLnk 0
  StrCpy $LegacyDesktopLnk 0
  !insertmacro RETIRE_LEGACY_INSTALL "WinGloss"
  !insertmacro RETIRE_LEGACY_INSTALL "WinGlass"
!macroend

!macro NSIS_HOOK_POSTINSTALL
  ${If} $LegacyStartMenuLnk = 1
  ${AndIfNot} ${FileExists} "$SMPROGRAMS\${PRODUCTNAME}.lnk"
    CreateShortcut "$SMPROGRAMS\${PRODUCTNAME}.lnk" "$INSTDIR\${MAINBINARYNAME}.exe"
    !insertmacro SetLnkAppUserModelId "$SMPROGRAMS\${PRODUCTNAME}.lnk"
  ${EndIf}
  ${If} $LegacyDesktopLnk = 1
  ${AndIfNot} ${FileExists} "$DESKTOP\${PRODUCTNAME}.lnk"
    CreateShortcut "$DESKTOP\${PRODUCTNAME}.lnk" "$INSTDIR\${MAINBINARYNAME}.exe"
    !insertmacro SetLnkAppUserModelId "$DESKTOP\${PRODUCTNAME}.lnk"
  ${EndIf}
!macroend
