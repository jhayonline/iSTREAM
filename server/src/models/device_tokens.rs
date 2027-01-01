use sea_orm::{entity::prelude::*, sea_query::OnConflict, ActiveValue, PaginatorTrait};

pub use super::_entities::device_tokens::{ActiveModel, Column, Entity, Model};
pub type DeviceTokens = Entity;

#[async_trait::async_trait]
impl ActiveModelBehavior for ActiveModel {
    async fn before_save<C>(self, _db: &C, insert: bool) -> std::result::Result<Self, DbErr>
    where
        C: ConnectionTrait,
    {
        if !insert && self.updated_at.is_unchanged() {
            let mut this = self;
            this.updated_at = sea_orm::ActiveValue::Set(chrono::Utc::now().into());
            Ok(this)
        } else {
            Ok(self)
        }
    }
}

impl Model {
    /// Remember a device; registering the same one twice changes nothing.
    ///
    /// # Errors
    /// When the query fails.
    pub async fn register(db: &DatabaseConnection, token: &str) -> Result<(), DbErr> {
        let row = ActiveModel {
            token: ActiveValue::Set(token.to_string()),
            ..Default::default()
        };
        let insert = Entity::insert(row)
            .on_conflict(OnConflict::column(Column::Token).do_nothing().to_owned());
        match insert.exec(db).await {
            Ok(_) | Err(DbErr::RecordNotInserted) => Ok(()),
            Err(error) => Err(error),
        }
    }

    /// How many devices have registered.
    ///
    /// # Errors
    /// When the query fails.
    pub async fn count(db: &DatabaseConnection) -> Result<u64, DbErr> {
        Entity::find().count(db).await
    }
}
