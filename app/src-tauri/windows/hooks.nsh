; Installer hooks for the Tauri NSIS template (per-machine install).
;
; Native messaging: Chrome, Edge, Brave, Chromium and Vivaldi find
; com.obskure.host through HKLM. Chromium reads the 32-bit registry view
; before the 64-bit one, so both point at our manifest. HKLM needs admin, so a
; program running as the user cannot point the extension at another host.
;
; Updates: Chrome starts obskure-host.exe again whenever the extension
; reconnects, and a running exe cannot be overwritten. Before files are copied
; the host is stopped and renamed out of the way (a running exe can still be
; renamed), so the new one always lands.
;
; The vault in %APPDATA%\Obskure is never touched here. The template's
; "Delete app data" box only removes %APPDATA%\dev.obskure.app and
; %LOCALAPPDATA%\dev.obskure.app.

!define OBSKURE_HOST "com.obskure.host"
!define OBSKURE_HOST_EXE "obskure-host.exe"
; The hook tests point these at a throwaway HKCU key.
!define /ifndef OBSKURE_REG_ROOT HKLM
!define /ifndef OBSKURE_REG_PREFIX "Software"

; Set before uninstalling when $INSTDIR holds our files, so the extension
; folder can be removed even if older versions left extra files in it.
Var ObskureOwnsInstDir

!macro ObskureForEachBrowser MACRO
  !insertmacro ${MACRO} "Google\Chrome"
  !insertmacro ${MACRO} "Microsoft\Edge"
  !insertmacro ${MACRO} "BraveSoftware\Brave-Browser"
  !insertmacro ${MACRO} "Chromium"
  !insertmacro ${MACRO} "Vivaldi"
!macroend

!macro ObskureInBothViews MACRO
  SetRegView 32
  !insertmacro ObskureForEachBrowser ${MACRO}
  ; x64 only: the template runs with the 64-bit view, leave it that way.
  SetRegView 64
  !insertmacro ObskureForEachBrowser ${MACRO}
!macroend

!macro ObskureRegisterHost BROWSER
  WriteRegStr ${OBSKURE_REG_ROOT} "${OBSKURE_REG_PREFIX}\${BROWSER}\NativeMessagingHosts\${OBSKURE_HOST}" "" "$INSTDIR\${OBSKURE_HOST}.json"
!macroend

!macro ObskureUnregisterHost BROWSER
  ; Only a registration that points at this install.
  ReadRegStr $0 ${OBSKURE_REG_ROOT} "${OBSKURE_REG_PREFIX}\${BROWSER}\NativeMessagingHosts\${OBSKURE_HOST}" ""
  ${If} $0 == "$INSTDIR\${OBSKURE_HOST}.json"
    DeleteRegKey ${OBSKURE_REG_ROOT} "${OBSKURE_REG_PREFIX}\${BROWSER}\NativeMessagingHosts\${OBSKURE_HOST}"
    DeleteRegKey /ifempty ${OBSKURE_REG_ROOT} "${OBSKURE_REG_PREFIX}\${BROWSER}\NativeMessagingHosts"
  ${EndIf}
!macroend

; Stops every process running the host, from any user, then renames the file.
; A host Chrome starts again in between runs from the new name and is stopped
; there. What cannot be deleted now goes with the next install or uninstall.
!macro ObskureMoveHostAside
  ${If} ${FileExists} "$INSTDIR\${OBSKURE_HOST_EXE}"
    !insertmacro RestartManager_ShutdownFile "$INSTDIR\${OBSKURE_HOST_EXE}" $0
    System::Call "kernel32::GetTickCount() i .r1"
    Rename "$INSTDIR\${OBSKURE_HOST_EXE}" "$INSTDIR\obskure-host.$1.old"
    !insertmacro RestartManager_ShutdownFile "$INSTDIR\obskure-host.$1.old" $0
  ${EndIf}
  Delete "$INSTDIR\obskure-host.*.old"
!macroend

; The template closes the app right after this hook. Closing it first means a
; cancelled prompt leaves the host untouched; the template's own check then
; finds nothing running.
!macro ObskureCloseApp
  !ifmacrodef CheckIfAppIsRunning
    !insertmacro CheckIfAppIsRunning "$INSTDIR\${MAINBINARYNAME}.exe" "${PRODUCTNAME}"
  !endif
!macroend

!macro NSIS_HOOK_PREINSTALL
  !insertmacro ObskureCloseApp
  !insertmacro ObskureMoveHostAside
!macroend

!macro NSIS_HOOK_POSTINSTALL
  !insertmacro ObskureInBothViews ObskureRegisterHost
  Delete "$INSTDIR\obskure-host.*.old"
!macroend

!macro NSIS_HOOK_PREUNINSTALL
  StrCpy $ObskureOwnsInstDir 0
  ${If} ${FileExists} "$INSTDIR\${MAINBINARYNAME}.exe"
  ${AndIf} ${FileExists} "$INSTDIR\${OBSKURE_HOST}.json"
    StrCpy $ObskureOwnsInstDir 1
  ${EndIf}
  !insertmacro ObskureCloseApp
  !insertmacro ObskureMoveHostAside
!macroend

!macro NSIS_HOOK_POSTUNINSTALL
  ; An update runs the old uninstaller first; the new install registers again.
  ${If} $UpdateMode <> 1
    !insertmacro ObskureInBothViews ObskureUnregisterHost
    ${If} $ObskureOwnsInstDir = 1
      RMDir /r "$INSTDIR\extension"
      RMDir "$INSTDIR"
    ${EndIf}
  ${EndIf}
!macroend
