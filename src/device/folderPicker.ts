// The one open question for a folder of the PC on a phone — asked through `api/localOs.ts` `pickFolder`, shown by `FolderPickerDialog.tsx`.

import { create } from 'zustand'

export interface FolderQuestion {
  title: string
  /** What had the focus — it goes back there. */
  opener: Element | null
  /** Answers and closes; `null` = no folder. */
  answer: (path: string | null) => void
}

export const useFolderPicker = create<{ question: FolderQuestion | null }>(() => ({ question: null }))

/** Answered with the picked path as the PC spells it, or `null`: cancelled, asked anew, or the phone went to another PC. */
export function pickPcFolder(title: string): Promise<string | null> {
  closeFolderPicker()
  return new Promise(resolve => {
    const question: FolderQuestion = {
      title,
      opener: document.activeElement,
      answer: path => {
        if (useFolderPicker.getState().question === question) useFolderPicker.setState({ question: null })
        resolve(path)
      },
    }
    useFolderPicker.setState({ question })
  })
}

export function closeFolderPicker(): void {
  useFolderPicker.getState().question?.answer(null)
}
