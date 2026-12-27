/**
 * Shared components for the desktop app and the extension popup.
 *
 * Styles are plain CSS. Import them once at the entry point, in this order:
 *   import "@obskure/ui/fonts.css";
 *   import "@obskure/ui/tokens.css";
 *   import "@obskure/ui/base.css";
 *   import "@obskure/ui/components.css";
 *
 * Every class name starts with `ob-`, so app and popup styles never collide.
 */

export { drawMoon, moonlight, bayer, type MoonOptions } from "./moon";
export { Moon, type MoonProps } from "./MoonCanvas";
export { Obscured, type ObscuredProps, type ObscuredHandle } from "./Obscured";
export { PasswordText, passwordRuns, type PasswordTextProps } from "./PasswordText";
export { Glyph, glyphFor, type GlyphProps } from "./Glyph";
export { Icon, type IconProps } from "./Icon";
export { ICONS, type IconName } from "./icons";
export { Button, IconButton, type ButtonProps, type ButtonVariant, type IconButtonProps } from "./Button";
export { Field, TextArea, type FieldProps, type TextAreaProps } from "./Field";
export { CodeInput, CODE_LENGTH, type CodeInputProps } from "./CodeInput";
export { Toggle, type ToggleProps } from "./Toggle";
export { Tooltip, type TooltipProps, type Side } from "./Tooltip";
export { ToastProvider, Toast, useToast, type ToastApi, type ToastInput, type ToastItem, type ToastProps, type ToastTone } from "./Toast";
export { Logo, type LogoProps } from "./Logo";
export { Resolve, type ResolveProps } from "./Resolve";
export { OtpCode, type OtpCodeProps } from "./OtpCode";
export { StrengthMeter, type StrengthMeterProps } from "./StrengthMeter";
export { useReducedMotion, useDevicePixelRatio, prefersReducedMotion } from "./motion";
