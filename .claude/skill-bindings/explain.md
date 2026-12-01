# explain 바인딩 — engram-dashboard

## 보관 위치

- 작업에 속한 설명 페이지(PRD 전 설계 논의 포함)는 전부 그 작업 폴더 `docs/process/<작업>/` 에 둔다 — `.claude/explain/` 에 두지 않는다. 폴더가 아직 없으면 사용자에게 묻는다. `.claude/explain/` 은 작업 밖 일회성만.
- 작업의 PRD·TRD 설명 페이지 = `docs/process/<작업>/spec-brief.html` — explain 「설계 검토 문서」다(고칠 때 회차 표시를 단다). 파일 이름의 brief 는 explain 「브리핑」 종류가 아니다.
- PRD·TRD를 따로 보이는 작업(implement 바인딩 「사용자용 HTML」) = `docs/process/<작업>/prd.html` · `trd.html` — 이것도 「설계 검토 문서」다.
- 작업의 최종 리뷰 보고서 = `docs/process/<작업>/final-report.html`
- `<작업>` = 그 작업의 `prd.md` · `trd.md`가 있는 폴더(예: `S25-preset-library`).
