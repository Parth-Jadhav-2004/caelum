export const siteOrigin = "https://caelum.parthjadhav.dev";
export const repo = "https://github.com/Parth-Jadhav-2004/caelum";
export const newTab = { target: "_blank", rel: "noopener noreferrer" };

export const sections = [
  [
    "Resources",
    [
      ["User guide", "", "website/guides/start.md"],
      ["Windows", "windows", "website/guides/windows.md"],
      ["Linux", "linux", "website/guides/linux.md"],
      [
        "Troubleshooting",
        "troubleshooting",
        "website/guides/troubleshooting.md",
      ],
    ],
  ],
  [
    "Project",
    [
      ["About", "about", "website/guides/about.md"],
      ["Changelog", "changelog", "CHANGELOG.md"],
    ],
  ],
  [
    "Legal",
    [
      ["Privacy", "privacy", "docs/privacy.md"],
      ["Security", "security", "SECURITY.md"],
      ["License", "license", "LICENSE"],
      ["Notices", "notices", "THIRD_PARTY_NOTICES.md"],
    ],
  ],
];
export function docUrl(slug) {
  return "/docs/" + (slug ? slug + "/" : "");
}
