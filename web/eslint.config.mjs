import nextVitals from "eslint-config-next/core-web-vitals"

export default [
  {
    ignores: [".next/**", ".next-*/**", ".open-next/**", "node_modules/**", "next-env.d.ts"],
  },
  ...nextVitals,
  {
    rules: {
      "@next/next/no-html-link-for-pages": "off",
      "react/no-unescaped-entities": "off",
      "react-hooks/purity": "warn",
      "react-hooks/set-state-in-effect": "warn",
    },
  },
]
