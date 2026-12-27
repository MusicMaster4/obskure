; Runs app/src-tauri/windows/hooks.nsh outside the Tauri template, against a
; throwaway folder and a throwaway HKCU key. Driven by scripts/hooks.test.mjs.
;
;   harness.exe /S /DIR=<folder> /STEP=preinstall|postinstall|uninstaller|shutdown /FILE=<path>
;   uninstall.exe /S _?=<folder>

Unicode true
Name "Obskure hooks harness"
OutFile "${OUT}"
RequestExecutionLevel user
SilentInstall silent
SilentUnInstall silent
InstallDir "$TEMP\obskure-hooks-harness"

!include LogicLib.nsh
!include FileFunc.nsh
!include "Win\RestartManager.nsh"

!define MAINBINARYNAME "obskure"
!define PRODUCTNAME "Obskure"
!define OBSKURE_REG_ROOT HKCU
!define OBSKURE_REG_PREFIX "Software\ObskureHooksTest"

Var UpdateMode
Var Log

; Stands in for the template's macro: the test only checks that the hooks
; close the app before they touch the host.
!macro CheckIfAppIsRunning executablePath productName
  FileWrite $Log "close-app ${executablePath}$\r$\n"
!macroend

!include "${HOOKS}"

Section
  ${GetParameters} $R0
  ClearErrors
  ${GetOptions} $R0 "/DIR=" $INSTDIR
  ${GetOptions} $R0 "/STEP=" $R1
  ${GetOptions} $R0 "/FILE=" $R2
  StrCpy $UpdateMode 0
  FileOpen $Log "$INSTDIR\hooks.log" a
  FileSeek $Log 0 END
  ${If} $R1 == "preinstall"
    !insertmacro NSIS_HOOK_PREINSTALL
  ${ElseIf} $R1 == "postinstall"
    !insertmacro NSIS_HOOK_POSTINSTALL
  ${ElseIf} $R1 == "uninstaller"
    WriteUninstaller "$INSTDIR\uninstall.exe"
  ${ElseIf} $R1 == "shutdown"
    !insertmacro RestartManager_ShutdownFile "$R2" $0
    FileWrite $Log "shutdown $0$\r$\n"
  ${EndIf}
  FileWrite $Log "done $R1$\r$\n"
  FileClose $Log
SectionEnd

Section Uninstall
  StrCpy $UpdateMode 0
  FileOpen $Log "$INSTDIR\hooks.log" a
  FileSeek $Log 0 END
  !insertmacro NSIS_HOOK_PREUNINSTALL
  ; What the template deletes between the two hooks: the files of this version.
  Delete "$INSTDIR\${MAINBINARYNAME}.exe"
  Delete "$INSTDIR\com.obskure.host.json"
  Delete "$INSTDIR\obskure-host.exe"
  Delete "$INSTDIR\extension\manifest.json"
  RMDir "$INSTDIR\extension"
  !insertmacro NSIS_HOOK_POSTUNINSTALL
  FileWrite $Log "done uninstall$\r$\n"
  FileClose $Log
SectionEnd
