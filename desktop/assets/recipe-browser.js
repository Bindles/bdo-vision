function renderRecipeList() {
      var durSel = selectedRecipe && selectedRecipe.id === "durability_timer" ? " selected" : "";
      var durCard = '<button class="recipe-card dur-recipe' + durSel + '" data-id="durability_timer"><div style="flex:1;min-width:0"><div class="rtype"><span class="badge-dur">Tool Timer</span></div><div class="rname">Time from Durability</div><div class="rmats">Manual or side-app OCR</div></div><div class="rsell">⏱</div></button>';
      var tabs = '<div class="cat-row" style="margin-bottom:10px;" id="recipeTabs">' +
        '<button type="button" class="cat-btn' + (recipeTab==="alchemy"?" active":"") + '" data-rtab="alchemy">⚗ Alchemy</button>' +
        '<button type="button" class="cat-btn' + (recipeTab==="cooking"?" active":"") + '" data-rtab="cooking">🍳 Cooking</button>' +
        '</div>';
      var list = RECIPES.filter(function(r) { return r.type === recipeTab; })
        .slice().sort(function(a,b){ return a.name.localeCompare(b.name); });
      var rest = list.map(function(r) {
        var badge = r.type === "alchemy" ? '<span class="badge-alc">Alchemy</span>' : '<span class="badge-cook">Cooking</span>';
        var sel = selectedRecipe && selectedRecipe.id === r.id ? " selected" : "";
        return '<button class="recipe-card' + sel + '" data-id="' + r.id + '"><div style="flex:1;min-width:0"><div class="rtype">' + badge + '</div><div class="rname">' + r.name + '</div><div class="rmats">' + r.mats.length + ' mats · ' + r.secPerBatch + 's/batch</div></div><div class="rsell">' + fmt(r.sell) + '</div></button>';
      }).join("");
      document.getElementById("recipeList").innerHTML = durCard + tabs + rest;
      var tabEl = document.getElementById("recipeTabs");
      if (tabEl) tabEl.onclick = function(e) {
        var b = e.target.closest("[data-rtab]");
        if (!b) return;
        recipeTab = b.getAttribute("data-rtab");
        renderRecipeList();
      };
    }
