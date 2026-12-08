# Noter Architecture Decision Records

Architecture decision records capture narrow choices that are expensive to
reverse or safety-critical. A record is Proposed, Accepted, Superseded, or
Rejected. Accepted records govern implementation together with the product
requirements.

| ADR | Status | Decision |
| --- | --- | --- |
| [0001](0001-egui-and-editor-gate.md) | Accepted | Keep egui and gate the production editor |
| [0002](0002-encoding-and-line-endings.md) | Accepted | Strict UTF-8 and non-normalizing EOL policy |
| [0003](0003-durable-replacement.md) | Accepted | Durable platform replacement protocol |
| [0004](0004-unix-recovery-namespace.md) | Accepted | Unix recovery namespace binding and retirement |
| [0005](0005-windows-recovery-replacement.md) | Accepted | Windows predecessor-preserving recovery replacement |
| [0006](0006-windows-local-recovery-root.md) | Accepted | Windows local recovery root and legacy review |
| [0007](0007-unix-retained-save-cleanup.md) | Proposed | Unix retained save-sibling cleanup policy |
