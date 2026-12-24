; The app puts itself on the PATH; its uninstaller takes it off again. The app does it, because
; the texts of an installer are too short for a long PATH.
!macro NSIS_HOOK_PREUNINSTALL
  nsExec::Exec '"$INSTDIR\tether.exe" --no-word'
  Pop $0
!macroend
