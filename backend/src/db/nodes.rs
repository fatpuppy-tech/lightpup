use crate::{AppResult, Error};

use super::{Database, Node};

impl Database {
    pub async fn create_node(&self, node: &Node) -> AppResult<()> {
        sqlx::query(
            "INSERT INTO nodes (id, name, address, ssh_user, ssh_key_path, ssh_key_content, \
             is_active, created_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
        )
        .bind(&node.id)
        .bind(&node.name)
        .bind(&node.address)
        .bind(&node.ssh_user)
        .bind(&node.ssh_key_path)
        .bind(&node.ssh_key_content)
        .bind(node.is_active)
        .bind(&node.created_at)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    pub async fn update_node(&self, node: &Node) -> AppResult<()> {
        sqlx::query(
            "UPDATE nodes SET name = ?2, address = ?3, ssh_user = ?4, ssh_key_path = ?5, \
             ssh_key_content = ?6, is_active = ?7 WHERE id = ?1",
        )
        .bind(&node.id)
        .bind(&node.name)
        .bind(&node.address)
        .bind(&node.ssh_user)
        .bind(&node.ssh_key_path)
        .bind(&node.ssh_key_content)
        .bind(node.is_active)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    pub async fn delete_node(&self, id: &str) -> AppResult<()> {
        sqlx::query("DELETE FROM nodes WHERE id = ?1")
            .bind(id)
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    pub async fn get_nodes(&self) -> AppResult<Vec<Node>> {
        let rows = sqlx::query_as::<_, Node>(
            "SELECT id, name, address, ssh_user, ssh_key_path, ssh_key_content, is_active, created_at FROM nodes ORDER BY created_at DESC",
        )
        .fetch_all(&self.pool)
        .await?;
        Ok(rows)
    }

    pub async fn get_node(&self, id: &str) -> AppResult<Node> {
        let row = sqlx::query_as::<_, Node>(
            "SELECT id, name, address, ssh_user, ssh_key_path, ssh_key_content, is_active, created_at FROM nodes WHERE id = ?1",
        )
        .bind(id)
        .fetch_optional(&self.pool)
        .await?
        .ok_or_else(|| Error::NotFound(format!("Node {} not found", id)))?;
        Ok(row)
    }
}
