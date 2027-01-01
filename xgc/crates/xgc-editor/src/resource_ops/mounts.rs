//! 只在按下挂载行按钮时记录反射事务。列表不另建副本，也不按文件名猜测目标行。
use super::{Binding, EditorState, EntityId};
use crate::properties::{containers::Structure, Change, FieldTransaction};

pub struct ScriptMount {
    index: usize,
    field: FieldTransaction,
}

impl ScriptMount {
    pub fn capture(
        state: &EditorState,
        entity: EntityId,
        index: usize,
    ) -> Result<Self, &'static str> {
        let slot = Binding::Script(Some(index));
        if state.is_playing()
            || state.inspected() != Some(entity)
            || (state.inspector_pin().is_none() && !state.group().is_empty())
            || slot.current(state, entity).is_none()
        {
            return Err("Select a script in Inspector outside Play.");
        }
        Ok(Self {
            index,
            field: FieldTransaction::begin(
                state,
                Some(entity),
                slot.component().0,
                slot.field().into(),
            ),
        })
    }

    pub fn move_to(mut self, state: &mut EditorState, to: usize) -> Result<bool, String> {
        let operation = Structure::MoveIndex {
            from: self.index,
            to,
        };
        self.field
            .commit(state, Change::Structure(operation))
            .map(|n| n != 0)
    }

    pub fn remove(mut self, state: &mut EditorState) -> Result<(), String> {
        self.field
            .commit(state, Change::Structure(Structure::RemoveIndex(self.index)))
            .map(|_| ())
    }
}
