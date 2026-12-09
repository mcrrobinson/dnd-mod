package mattonfire.dnd.classes;

import net.minecraft.item.Item;
import net.minecraft.item.ItemGroup;
import net.minecraft.item.SwordItem;
import net.minecraft.item.ToolMaterial;

public class MonkStaff extends SwordItem {
    protected MonkStaff(ToolMaterial toolMaterial){
        super(toolMaterial, 9, -2.2F, new Item.Settings().group(ItemGroup.COMBAT));
    }
}
