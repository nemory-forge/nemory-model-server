import { t, type AppLanguage } from "./language";

export function LanguageSelect({ value, onChange, className, disabled }: {
  value: AppLanguage;
  onChange: (language: AppLanguage) => void;
  className?: string;
  disabled?: boolean;
}) {
  return <label className={className}>
    <span>{t("Sprache")}</span>
    <select aria-label={t("Sprache")} value={value} disabled={disabled} onChange={event=>onChange(event.target.value === "en" ? "en" : "de")}>
      <option value="de" lang="de">Deutsch</option>
      <option value="en" lang="en">English</option>
    </select>
  </label>;
}
