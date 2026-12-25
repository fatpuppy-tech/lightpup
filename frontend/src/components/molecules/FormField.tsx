import type { ReactNode } from 'react'

type FormFieldProps = {
  label: string
  hint?: ReactNode
  children: ReactNode
}

/** A labelled form control. The label wraps the control, so clicking it focuses the control. */
export function FormField({ label, hint, children }: FormFieldProps) {
  return (
    <label className="block">
      <span className="mb-1 block text-xs font-medium text-zinc-400">{label}</span>
      {children}
      {hint && <span className="mt-1 block text-xs text-zinc-500">{hint}</span>}
    </label>
  )
}
