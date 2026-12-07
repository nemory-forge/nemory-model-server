import { getVersion } from "@tauri-apps/api/app";
import guideGerman from "../ANLEITUNG.html?raw";
import guideEnglishBody from "../ANLEITUNG.en.html?raw";
import { installGuideNavigation } from "./guideNavigation";
import { t, type AppLanguage } from "./language";

const guideEnglish = guideGerman.slice(0, guideGerman.indexOf("</head>") + "</head>".length)
  .replace('lang="de"', 'lang="en"')
  .replace("Nemory Model Server – Handbuch", "Nemory Model Server – Manual") + guideEnglishBody + "</html>";

export default function OfflineGuide({ language, section }: { language: AppLanguage; section: string | null }) {
  return <iframe
    className="guide-frame"
    title={t("Nemory Model Server Handbuch")}
    sandbox="allow-same-origin"
    referrerPolicy="no-referrer"
    srcDoc={language === "en" ? guideEnglish : guideGerman}
    onLoad={event => {
      const doc = event.currentTarget.contentDocument;
      if (!doc) return;
      installGuideNavigation(doc, section);
      const badge = doc.getElementById("guide-app-version");
      if (badge) void getVersion().then(version => {
        badge.textContent = "Version " + version;
        badge.hidden = false;
      }).catch(() => {});
    }}
  />;
}
