# adr 바인딩 — engram-dashboard

## 서기 스크립트 실명령

저장소 루트에서 실행한다. 모든 호출에 `--format en --anchor-roots crates,src,src-tauri,scripts`를 붙인다 — `--format en`이 빠지면 스크립트가 한국어 형식(ko)으로 읽고 써서 ADR이 깨지고, `--anchor-roots`가 빠진 `lint`는 코드 앵커 검사를 건너뛴다. 폴더·인덱스 파일은 스크립트 기본값이 dashboard 실값이고, 상태 어휘·템플릿은 `--format en`의 기본값을 쓴다 — 플래그를 더 주지 않는다.

```bash
node <skill>/scripts/adr.mjs new --title "<한 줄 제목>" [--status Accepted|Proposed] --format en --anchor-roots crates,src,src-tauri,scripts
node <skill>/scripts/adr.mjs supersede --old <N> --mode full --title "<새 제목>" --format en --anchor-roots crates,src,src-tauri,scripts
node <skill>/scripts/adr.mjs supersede --old <N> --mode partial --clause "<바뀐 조항>" --title "<새 제목>" --format en --anchor-roots crates,src,src-tauri,scripts
node <skill>/scripts/adr.mjs supersede --old <N> --clause "<조항>" --old <M> --clause "<조항>" --mode partial --title "<새 제목>" --format en --anchor-roots crates,src,src-tauri,scripts
node <skill>/scripts/adr.mjs link --old <N> --new <M> --mode full --format en --anchor-roots crates,src,src-tauri,scripts
node <skill>/scripts/adr.mjs link --old <N> --new <M> --mode partial --clause "<바뀐 조항>" --format en --anchor-roots crates,src,src-tauri,scripts
node <skill>/scripts/adr.mjs link --old <N> --new <M> --mode partial --clause "<새 조항 전문>" --rewrite-clause --format en --anchor-roots crates,src,src-tauri,scripts
node <skill>/scripts/adr.mjs lint --format en --anchor-roots crates,src,src-tauri,scripts
node <skill>/scripts/adr.mjs index --check --format en --anchor-roots crates,src,src-tauri,scripts   # 읽기 전용 — 쓰지 않고 diff만
node <skill>/scripts/adr.mjs index --write --format en --anchor-roots crates,src,src-tauri,scripts   # 인덱스를 본문에서 다시 만들어 쓴다(커밋 안 함)
node <skill>/scripts/adr.mjs reformat --to en --rename --format en --anchor-roots crates,src,src-tauri,scripts   # ko 형식 ADR을 en 형식·영문 파일명으로 바꾼다(커밋 안 함)
```

- 실데이터 밖 시험은 `--dir <임시 폴더> --no-git`으로 돌린다.
- `reformat`은 master를 병합한 브랜치에 ko 형식 ADR(`- 상태:` · 한글 파일명)이 들어왔을 때 쓴다 — 병합 충돌을 먼저 풀고(`docs/decisions/README.md` 충돌은 master 쪽을 받고 `index --write`) 돌린다. 출력의 `outsideReferences`(폴더 밖 참조)와 `leftovers`는 손으로 고치고 `lint`로 확인한다(`ko-token-in-en-format`). 절차 = 스킬 flow §2-7.

## 형식

- en — 키 `- Status:` · `- Related:`, 전체 폐기 `Superseded by ADR-N`, 부분 폐기 도장 ` · partly replaced by ADR-N (조항)`, ASCII 슬러그. 모든 명령에 `--format en`(위 실명령).

## ADR 폴더 · 파일명

- 폴더 = `docs/decisions/` · 파일명 = `NNNN-<슬러그>.md`(4자리 번호, 슬러그는 스크립트가 H1 제목에서 ASCII로 만든다). 예: `docs/decisions/0012-test-strategy-module-isolation-harness-tdd.md`.

## 스캐폴드 템플릿

- en 형식 표준 템플릿(`adr.template.en.md`)을 쓴다 — `--template`을 주지 않는다. 섹션 구조(Context · Decision · Rejected alternatives · Rationale · Consequences / invariants)가 `docs/decisions/README.md` 「Template」과 같다.

## 인덱스 위치 · 형식

- `docs/decisions/README.md`의 `## Index` 표(`| # | Title | Status |`). 스크립트가 본문 H1·상태줄에서 다시 만든다 — 손으로 고치지 않는다.

## 상태 어휘

- `Accepted` · `Proposed` · `Superseded` · `Rejected` — 범례 = `docs/decisions/README.md` 「Status legend」.

## 앵커 명령

- 코드 앵커 루트 = `crates,src,src-tauri,scripts`(위 실명령의 `--anchor-roots`). 앵커 형식의 정본 = `.claude/skill-bindings/code-conventions.md` §주석.

## 채번 push

- push하지 않는다(`--push` 없음). 이 저장소의 워크트리들은 `.git` 하나를 같이 써서, 스크립트의 커밋은 다른 워크트리의 채번 스캔(`git log --all`)에 바로 보인다.
