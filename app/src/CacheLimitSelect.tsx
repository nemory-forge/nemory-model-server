import {useState} from "react";
import {getAppLanguage, t} from "./language";

export const ramCachePresets = [0, 256, 512, 1024, 2048, 4096, 8192];
export const profileCachePresets = [256, 512, 1024, 2048, 4096];
export const totalCachePresets = [2048, 5120, 10240, 20480];

export function cacheSize(mib: number) {
  if (mib === 0) return "0 MiB";
  if (mib < 1) return "< 1 MiB";
  const large = mib >= 1024;
  return (large ? mib / 1024 : mib).toLocaleString(getAppLanguage(), {maximumFractionDigits: 1}) + (large ? " GiB" : " MiB");
}

export function CacheLimitSelect({label,value,presets,disabled,standard,onChange}: {
  label: string; value: number | null; presets: number[]; disabled: boolean;
  standard?: boolean; onChange: (value: number | null) => void;
}) {
  const [editingCustom,setEditingCustom] = useState(false);
  const useCustom = editingCustom || value !== null && !presets.includes(value);
  return <div className="field cache-limit-field">
    <label>
      {label}
      <select aria-label={label} value={useCustom ? "custom" : value ?? "standard"} disabled={disabled}
        onChange={event=>{
          const item = event.currentTarget.value;
          setEditingCustom(item === "custom");
          if (item === "custom") {
            if (value === null || value === 0) onChange(1024);
          } else {
            onChange(item === "standard" ? null : Number(item));
          }
        }}>
        {standard && <option value="standard">{t("Laufzeitstandard")}</option>}
        {presets.map(size=><option key={size} value={size}>{size === 0 ? t("Aus") : cacheSize(size)}</option>)}
        <option value="custom">{t("Benutzerdefiniert")}</option>
      </select>
    </label>
    {useCustom && <label>
      {t("Eigene Größe (MiB)")}
      <input type="number" min={1} max={2147483647} step={1} value={value ?? ""} disabled={disabled}
        onChange={event=>onChange(event.currentTarget.valueAsNumber)}/>
    </label>}
  </div>;
}
